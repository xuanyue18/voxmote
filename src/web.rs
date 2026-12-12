//! Embedded zero-CDN Chinese Web UI + REST & SSE API server (Axum 0.8).

use anyhow::Result;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::stream::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tracing::{info, warn};

use crate::actions::execute_action;
use crate::atvv::{
    list_bluetooth_devices, pair_and_connect_device, start_bluetooth_scan, stop_bluetooth_scan,
};
use crate::audio::record_test_wav;
use crate::config::{load_or_create_config, save_config, Action, AppConfig, Profile};
use crate::input_engine::list_evdev_devices;
use crate::keymap::default_buttons;
use crate::niri::refresh_active_profile;
use crate::remote_model::active_remote_model;
use crate::state::{AppState, AtvvCommand, LiveEvent};
use crate::uinput_emitter::UinputEmitter;
use crate::wetypex::{bind_wetypex_microphone, inspect_status_cached, restore_wetypex_microphone};

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLE_CSS: &str = include_str!("../web/style.css");
const APP_JS: &str = include_str!("../web/app.js");

#[derive(Clone)]
pub struct WebContext {
    pub state: Arc<AppState>,
    pub emitter: Arc<UinputEmitter>,
}

fn api_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "error": msg.into() }))).into_response()
}

async fn index_html() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn style_css() -> Response {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE_CSS).into_response()
}

async fn app_js() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
        .into_response()
}

/// Zero-fork in-memory status snapshot (never spawns subprocesses).
async fn get_status(State(ctx): State<WebContext>) -> Json<Value> {
    let remote = ctx.state.remote.read().await.clone();
    let audio = ctx.state.audio.read().await.clone();
    let niri = ctx.state.niri.read().await.clone();
    let wetypex = inspect_status_cached(&ctx.state).await;
    let uinput_ready = ctx.emitter.is_ready();
    let permissions = ctx
        .state
        .status_cache
        .permissions_snapshot(
            Some(audio.virtual_mic_ready),
            Some(niri.connected),
            Some(uinput_ready),
        )
        .await;
    let capture_mode = *ctx.state.capture_mode.read().await;
    let bluetooth_scanning = *ctx.state.bluetooth_scanning.read().await;
    let recent_actions: Vec<_> = ctx.state.recent_actions.read().await.iter().cloned().collect();
    let recent_captures: Vec<_> = ctx.state.recent_captures.read().await.iter().cloned().collect();

    Json(json!({
        "ok": true,
        "remote": remote,
        "remote_model": active_remote_model().meta(),
        "audio": audio,
        "niri": niri,
        "wetypex": wetypex,
        "permissions": permissions,
        "uinput_ready": uinput_ready,
        "capture_mode": capture_mode,
        "bluetooth_scanning": bluetooth_scanning,
        "buttons": default_buttons(),
        "recent_actions": recent_actions,
        "recent_captures": recent_captures
    }))
}

#[derive(Deserialize, Default)]
struct RefreshReq {
    #[serde(default)]
    force: bool,
}

/// Refresh cached permissions (60s TTL) & WeTypeX probe (15s TTL) on explicit request.
async fn refresh_diagnostics(
    State(ctx): State<WebContext>,
    body: Option<Json<RefreshReq>>,
) -> Json<Value> {
    let force = body.map(|b| b.force).unwrap_or(false);
    if force && !ctx.emitter.is_ready() {
        let _ = ctx.emitter.ensure_ready();
    }
    let (mut permissions, _) = tokio::join!(
        ctx.state.status_cache.refresh_permissions(force),
        ctx.state.status_cache.refresh_wetypex(force)
    );
    if ctx.state.audio.read().await.virtual_mic_ready {
        permissions.pipewire_ok = true;
    }
    if ctx.state.niri.read().await.connected {
        permissions.niri_ok = true;
    }
    if ctx.emitter.is_ready() {
        permissions.uinput_rw = true;
    }
    let wetypex = inspect_status_cached(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({
        "ok": true,
        "permissions": permissions,
        "wetypex": wetypex
    }))
}

async fn sse_events(
    State(ctx): State<WebContext>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = ctx.state.events_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(ev) => {
            let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
            Some(Ok(Event::default().data(data)))
        }
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn get_config(State(ctx): State<WebContext>) -> Json<Value> {
    let cfg = ctx.state.config.read().await.clone();
    Json(json!({ "ok": true, "config": cfg }))
}

async fn put_config(State(ctx): State<WebContext>, Json(mut new_cfg): Json<AppConfig>) -> Response {
    if new_cfg.profiles.is_empty() {
        return api_err(StatusCode::BAD_REQUEST, "至少需要保留一个 Profile");
    }
    if !new_cfg.profiles.iter().any(|p| p.is_default || p.id == "default") {
        new_cfg.profiles[0].is_default = true;
    }

    if let Err(e) = save_config(&ctx.state.config_path, &new_cfg) {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存配置失败: {e}"));
    }

    {
        let mut guard = ctx.state.config.write().await;
        *guard = new_cfg.clone();
    }
    ctx.state.bump_config_rev();
    refresh_active_profile(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "config": new_cfg })).into_response()
}

async fn reload_config(State(ctx): State<WebContext>) -> Response {
    match load_or_create_config(&ctx.state.config_path) {
        Ok(cfg) => {
            *ctx.state.config.write().await = cfg.clone();
            ctx.state.bump_config_rev();
            refresh_active_profile(&ctx.state).await;
            ctx.state.emit(LiveEvent::StatusChanged);
            Json(json!({ "ok": true, "config": cfg })).into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("重载配置失败: {e}")),
    }
}

async fn create_profile(State(ctx): State<WebContext>, Json(profile): Json<Profile>) -> Response {
    if profile.id.trim().is_empty() || profile.name.trim().is_empty() {
        return api_err(StatusCode::BAD_REQUEST, "Profile ID 与名称不能为空");
    }
    let updated = {
        let mut cfg = ctx.state.config.write().await;
        if cfg.profiles.iter().any(|p| p.id == profile.id) {
            return api_err(StatusCode::CONFLICT, format!("Profile ID 已存在: {}", profile.id));
        }
        cfg.profiles.push(profile);
        cfg.clone()
    };
    if let Err(e) = save_config(&ctx.state.config_path, &updated) {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存配置失败: {e}"));
    }
    refresh_active_profile(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "config": updated })).into_response()
}

async fn update_profile(
    State(ctx): State<WebContext>,
    Path(id): Path<String>,
    Json(mut profile): Json<Profile>,
) -> Response {
    profile.id = id.clone();
    let updated = {
        let mut cfg = ctx.state.config.write().await;
        let Some(slot) = cfg.profiles.iter_mut().find(|p| p.id == id) else {
            return api_err(StatusCode::NOT_FOUND, format!("未找到 Profile: {id}"));
        };
        if slot.is_default {
            profile.is_default = true;
        }
        *slot = profile;
        cfg.clone()
    };
    if let Err(e) = save_config(&ctx.state.config_path, &updated) {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存配置失败: {e}"));
    }
    refresh_active_profile(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "config": updated })).into_response()
}

async fn delete_profile(State(ctx): State<WebContext>, Path(id): Path<String>) -> Response {
    let updated = {
        let mut cfg = ctx.state.config.write().await;
        let Some(pos) = cfg.profiles.iter().position(|p| p.id == id) else {
            return api_err(StatusCode::NOT_FOUND, format!("未找到 Profile: {id}"));
        };
        if cfg.profiles[pos].is_default || cfg.profiles[pos].id == "default" {
            return api_err(StatusCode::BAD_REQUEST, "全局默认 Profile 不可删除");
        }
        cfg.profiles.remove(pos);
        cfg.clone()
    };
    if let Err(e) = save_config(&ctx.state.config_path, &updated) {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存配置失败: {e}"));
    }
    refresh_active_profile(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "config": updated })).into_response()
}

async fn reset_default_profiles(State(ctx): State<WebContext>) -> Response {
    let updated = {
        let mut cfg = ctx.state.config.write().await;
        cfg.reset_default_profiles();
        cfg.clone()
    };
    if let Err(e) = save_config(&ctx.state.config_path, &updated) {
        return api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("恢复推荐预设失败: {e}"),
        );
    }
    ctx.state.bump_config_rev();
    refresh_active_profile(&ctx.state).await;
    ctx.state.emit(LiveEvent::StatusChanged);
    info!("已将三套默认方案恢复为推荐预设（保留蓝牙/语音/键码重绑与自定义方案）");
    Json(json!({ "ok": true, "config": updated })).into_response()
}

#[derive(Deserialize)]
struct TestMatchReq {
    app_id: String,
}

async fn test_profile_match(
    State(ctx): State<WebContext>,
    Json(req): Json<TestMatchReq>,
) -> Json<Value> {
    let cfg = ctx.state.config.read().await;
    let matched = cfg.resolve_profile(&req.app_id);
    Json(json!({
        "ok": true,
        "app_id": req.app_id,
        "profile_id": matched.map(|p| p.id.clone()).unwrap_or_default(),
        "profile_name": matched.map(|p| p.name.clone()).unwrap_or_default()
    }))
}

#[derive(Deserialize)]
struct CaptureReq {
    enabled: bool,
}

async fn set_capture_mode(
    State(ctx): State<WebContext>,
    Json(req): Json<CaptureReq>,
) -> Json<Value> {
    *ctx.state.capture_mode.write().await = req.enabled;
    if req.enabled {
        ctx.state.recent_captures.write().await.clear();
    }
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "capture_mode": req.enabled }))
}

#[derive(Deserialize)]
struct BindKeycodeReq {
    code: u16,
    button_id: String,
}

async fn bind_captured_keycode(
    State(ctx): State<WebContext>,
    Json(req): Json<BindKeycodeReq>,
) -> Response {
    let updated = {
        let mut cfg = ctx.state.config.write().await;
        cfg.device.keycode_overrides.insert(req.code, req.button_id);
        cfg.clone()
    };
    if let Err(e) = save_config(&ctx.state.config_path, &updated) {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存键码映射失败: {e}"));
    }
    ctx.state.bump_config_rev();
    ctx.state.emit(LiveEvent::StatusChanged);
    Json(json!({ "ok": true, "config": updated })).into_response()
}

async fn get_evdev_devices(State(ctx): State<WebContext>) -> Json<Value> {
    let (cfg_name, cfg_mac) = {
        let cfg = ctx.state.config.read().await;
        (
            cfg.device.evdev_name_match.clone(),
            cfg.device.bluetooth_mac.clone(),
        )
    };
    let bt_mac = ctx.state.remote.read().await.address.clone();
    let devices = list_evdev_devices(&cfg_name, &cfg_mac, bt_mac.as_deref());
    Json(json!({ "ok": true, "devices": devices }))
}

async fn get_bluetooth_devices(State(ctx): State<WebContext>) -> Response {
    let scanning = *ctx.state.bluetooth_scanning.read().await;
    match list_bluetooth_devices().await {
        Ok(devices) => Json(json!({
            "ok": true,
            "scanning": scanning,
            "devices": devices
        }))
        .into_response(),
        Err(e) => api_err(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ScanReq {
    action: String,
    duration_secs: Option<u64>,
}

async fn bluetooth_scan(State(ctx): State<WebContext>, Json(req): Json<ScanReq>) -> Response {
    match req.action.as_str() {
        "start" => match start_bluetooth_scan(ctx.state.clone(), req.duration_secs.unwrap_or(20)).await {
            Ok(()) => Json(json!({ "ok": true, "scanning": true })).into_response(),
            Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        "stop" => {
            stop_bluetooth_scan(ctx.state.clone()).await;
            Json(json!({ "ok": true, "scanning": false })).into_response()
        }
        other => api_err(StatusCode::BAD_REQUEST, format!("未知扫描动作: {other}")),
    }
}

#[derive(Deserialize)]
struct PairReq {
    address: String,
    #[serde(default)]
    save_as_default: bool,
}

async fn bluetooth_pair(State(ctx): State<WebContext>, Json(req): Json<PairReq>) -> Response {
    match pair_and_connect_device(&req.address).await {
        Ok(info) => {
            if req.save_as_default {
                let updated = {
                    let mut cfg = ctx.state.config.write().await;
                    cfg.device.bluetooth_mac = info.address.clone();
                    cfg.clone()
                };
                let _ = save_config(&ctx.state.config_path, &updated);
            }
            let _ = ctx.state.atvv_cmd_tx.try_send(AtvvCommand::Reconnect);
            ctx.state.emit(LiveEvent::BluetoothUpdated);
            ctx.state.emit(LiveEvent::StatusChanged);
            Json(json!({ "ok": true, "device": info })).into_response()
        }
        Err(e) => api_err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn bluetooth_reconnect(State(ctx): State<WebContext>) -> Json<Value> {
    let _ = ctx.state.atvv_cmd_tx.try_send(AtvvCommand::Reconnect);
    Json(json!({ "ok": true }))
}

async fn wetypex_bind_mic(State(ctx): State<WebContext>) -> Response {
    match bind_wetypex_microphone() {
        Ok(target) => {
            ctx.state.status_cache.invalidate_and_refresh_wetypex().await;
            let status = inspect_status_cached(&ctx.state).await;
            ctx.state.emit(LiveEvent::StatusChanged);
            Json(json!({ "ok": true, "target": target, "wetypex": status })).into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("绑定麦克风失败: {e:#}")),
    }
}

async fn wetypex_restore_mic(State(ctx): State<WebContext>) -> Response {
    match restore_wetypex_microphone() {
        Ok(restored) => {
            ctx.state.status_cache.invalidate_and_refresh_wetypex().await;
            let status = inspect_status_cached(&ctx.state).await;
            ctx.state.emit(LiveEvent::StatusChanged);
            Json(json!({ "ok": true, "restored": restored, "wetypex": status })).into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("恢复麦克风失败: {e:#}")),
    }
}

#[derive(Deserialize)]
struct RecordTestReq {
    duration_secs: Option<u64>,
}

#[derive(Serialize)]
struct RecordTestResp {
    ok: bool,
    rms: f32,
    peak: f32,
    bytes: usize,
    wav_base64: String,
}

async fn audio_test_record(Json(req): Json<RecordTestReq>) -> Response {
    let dur = req.duration_secs.unwrap_or(3).clamp(1, 6);
    match record_test_wav(dur).await {
        Ok((wav, rms, peak)) => {
            let encoded = encode_base64(&wav);
            Json(RecordTestResp {
                ok: true,
                rms,
                peak,
                bytes: wav.len(),
                wav_base64: encoded,
            })
            .into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("测试录音失败: {e:#}")),
    }
}

#[derive(Deserialize)]
struct TestActionReq {
    profile_id: String,
    button_id: String,
    trigger: String, // "short_press" | "long_press"
    #[serde(default)]
    action: Option<Action>,
}

async fn test_action(State(ctx): State<WebContext>, Json(req): Json<TestActionReq>) -> Response {
    let action_opt = match req.action {
        Some(act) => Some(act),
        None => {
            let cfg = ctx.state.config.read().await;
            cfg.profiles
                .iter()
                .find(|p| p.id == req.profile_id)
                .and_then(|p| p.bindings.get(&req.button_id))
                .and_then(|b| match req.trigger.as_str() {
                    "long_press" => b.long_press.clone(),
                    _ => Some(b.short_press.clone()),
                })
        }
    };

    let Some(action) = action_opt else {
        return api_err(StatusCode::NOT_FOUND, "未找到对应的按键动作配置");
    };
    if matches!(action, Action::None) {
        return api_err(StatusCode::BAD_REQUEST, "当前触发方式未配置动作（禁用）");
    }

    match execute_action(
        &ctx.state,
        &ctx.emitter,
        "web_test",
        &req.button_id,
        &req.trigger,
        &req.profile_id,
        &action,
    )
    .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("触发测试动作失败: {e:#}")),
    }
}

/// Minimal zero-dependency RFC 4648 base64 encoder for WAV audio preview.
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn build_router(ctx: WebContext) -> Router {
    Router::new()
        .route("/", get(index_html))
        .route("/style.css", get(style_css))
        .route("/app.js", get(app_js))
        .route("/api/status", get(get_status))
        .route("/api/status/refresh", post(refresh_diagnostics))
        .route("/api/diagnostics/refresh", post(refresh_diagnostics))
        .route("/api/events", get(sse_events))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/config/reload", post(reload_config))
        .route("/api/profiles", post(create_profile))
        .route("/api/profiles/reset-defaults", post(reset_default_profiles))
        .route("/api/profiles/test-match", post(test_profile_match))
        .route("/api/profiles/{id}", put(update_profile).delete(delete_profile))
        .route("/api/capture", post(set_capture_mode))
        .route("/api/capture/bind", post(bind_captured_keycode))
        .route("/api/devices/evdev", get(get_evdev_devices))
        .route("/api/bluetooth/devices", get(get_bluetooth_devices))
        .route("/api/bluetooth/scan", post(bluetooth_scan))
        .route("/api/bluetooth/pair", post(bluetooth_pair))
        .route("/api/bluetooth/reconnect", post(bluetooth_reconnect))
        .route("/api/wetypex/bind-mic", post(wetypex_bind_mic))
        .route("/api/wetypex/restore-mic", post(wetypex_restore_mic))
        .route("/api/audio/test-record", post(audio_test_record))
        .route("/api/actions/test", post(test_action))
        .with_state(ctx)
}

pub async fn run_web_server(
    ctx: WebContext,
    bind: &str,
    port: u16,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let addr: SocketAddr = format!("{bind}:{port}").parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("本地 Web 配置界面已启动: http://{addr}");
    let app = build_router(ctx);

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }
                if shutdown_rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        .map_err(|e| {
            warn!("Web 服务退出: {e}");
            e.into()
        })
}
