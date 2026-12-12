mod actions;
mod atvv;
mod audio;
mod config;
mod input_engine;
mod keymap;
mod niri;
mod remote_model;
mod state;
mod status_cache;
mod uinput_emitter;
mod web;
mod wetypex;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::config::{default_config_path, load_or_create_config};
use crate::state::{AppState, LiveEvent};
use crate::uinput_emitter::UinputEmitter;
use crate::web::WebContext;

#[derive(Debug, Parser)]
#[command(
    name = "voxmote",
    version,
    about = "VoxMote：谷歌语音遥控器 (ATVV) 虚拟麦克风、Niri 应用感知快捷面板与 fcitx5-wetypex 语音联动"
)]
struct Cli {
    /// 配置文件路径（默认 ~/.config/voxmote/config.json）
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// 覆盖 Web 服务监听地址
    #[arg(long)]
    bind: Option<String>,

    /// 覆盖 Web 服务端口
    #[arg(short, long)]
    port: Option<u16>,

    /// 仅打印环境权限自检结果并退出
    #[arg(long)]
    check: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("voxmote=info,warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let cli = Cli::parse();

    if cli.check {
        let perms = state::check_permissions().await;
        println!("{}", serde_json::to_string_pretty(&perms)?);
        return Ok(());
    }

    let cfg_path = cli.config.unwrap_or_else(default_config_path);
    let cfg = load_or_create_config(&cfg_path)?;
    let bind = cli.bind.unwrap_or_else(|| cfg.server.bind.clone());
    let port = cli.port.unwrap_or(cfg.server.port);

    info!(
        config = %cfg_path.display(),
        web = format!("http://{bind}:{port}"),
        "启动 voxmote 守护进程"
    );

    let (atvv_cmd_tx, atvv_cmd_rx) = mpsc::channel(32);
    let (audio_cmd_tx, audio_cmd_rx) = mpsc::channel(32);
    let (voice_tx, voice_rx) = mpsc::channel(32);
    let (pcm_tx, pcm_rx) = mpsc::channel(128);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let state = AppState::new(
        cfg_path,
        cfg,
        atvv_cmd_tx,
        audio_cmd_tx,
        voice_tx,
        pcm_tx,
    );
    let emitter = Arc::new(UinputEmitter::new());

    // If /dev/uinput wasn't ready during early boot (udev ACL / module load race),
    // lazily retry until available and notify the UI once ready (zero overhead once ready).
    if !emitter.is_ready() {
        let retry_emitter = emitter.clone();
        let retry_state = state.clone();
        let mut retry_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = retry_shutdown.changed() => {
                        if *retry_shutdown.borrow() {
                            break;
                        }
                    }
                    _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {
                        if let Ok(true) = retry_emitter.ensure_ready() {
                            let _ = retry_state.status_cache.refresh_permissions(true).await;
                            retry_state.emit(LiveEvent::StatusChanged);
                            break;
                        }
                    }
                }
            }
        });
    }

    // Warm up permissions & WeTypeX caches once asynchronously so /api/status never forks
    {
        let warm_state = state.clone();
        tokio::spawn(async move {
            warm_state.status_cache.warm_up().await;
            warm_state.emit(LiveEvent::StatusChanged);
        });
    }

    let audio_handle = tokio::spawn(audio::run_audio_task(
        state.clone(),
        audio_cmd_rx,
        pcm_rx,
        shutdown_rx.clone(),
    ));
    let niri_handle = tokio::spawn(niri::run_niri_watcher(
        state.clone(),
        shutdown_rx.clone(),
    ));
    let voice_handle = tokio::spawn(wetypex::run_voice_coordinator(
        state.clone(),
        emitter.clone(),
        voice_rx,
        shutdown_rx.clone(),
    ));
    let atvv_handle = tokio::spawn(atvv::run_atvv_manager(
        state.clone(),
        atvv_cmd_rx,
        shutdown_rx.clone(),
    ));
    let input_handle = tokio::spawn(input_engine::run_input_engine(
        state.clone(),
        emitter.clone(),
        shutdown_rx.clone(),
    ));

    let web_ctx = WebContext {
        state: state.clone(),
        emitter: emitter.clone(),
    };
    let web_handle = tokio::spawn(async move {
        if let Err(e) = web::run_web_server(web_ctx, &bind, port, shutdown_rx.clone()).await {
            warn!("Web 服务异常退出: {e:#}");
        }
    });

    wait_for_shutdown_signal().await;
    info!("收到退出信号，正在优雅关闭 voxmote...");
    let _ = shutdown_tx.send(true);

    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let _ = tokio::join!(
            audio_handle,
            niri_handle,
            voice_handle,
            atvv_handle,
            input_handle,
            web_handle
        );
    })
    .await;

    info!("voxmote 已安全退出");
    Ok(())
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
