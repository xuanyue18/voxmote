//! Niri Wayland compositor IPC client (`niri msg -j event-stream` & `niri msg action`).

use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tracing::{debug, info, warn};

use crate::state::{AppState, LiveEvent, NiriStatus};

#[derive(Debug, Clone)]
struct WindowMeta {
    app_id: String,
    title: String,
}

async fn query_focused_window() -> Result<Option<(u64, WindowMeta)>> {
    let out = Command::new("niri")
        .args(["msg", "-j", "focused-window"])
        .output()
        .await
        .context("执行 niri msg -j focused-window 失败")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("niri msg focused-window 返回错误: {err}");
    }
    let val: Value = serde_json::from_slice(&out.stdout)?;
    if val.is_null() {
        return Ok(None);
    }
    let id = val.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let app_id = val
        .get("app_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = val
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok(Some((id, WindowMeta { app_id, title })))
}

async fn update_focused_state(state: &AppState, window_id: Option<u64>, app_id: String, title: String) {
    let (profile_id, profile_name) = {
        let cfg = state.config.read().await;
        match cfg.resolve_profile(&app_id) {
            Some(p) => (p.id.clone(), p.name.clone()),
            None => ("default".into(), "全局默认".into()),
        }
    };

    let changed = {
        let mut n = state.niri.write().await;
        let diff = n.window_id != window_id
            || n.app_id != app_id
            || n.title != title
            || n.active_profile_id != profile_id
            || !n.connected;
        n.connected = true;
        n.window_id = window_id;
        n.app_id = app_id;
        n.title = title;
        n.active_profile_id = profile_id;
        n.active_profile_name = profile_name;
        n.last_error = None;
        diff
    };

    if changed {
        let snapshot: NiriStatus = state.niri.read().await.clone();
        debug!(
            app_id = %snapshot.app_id,
            profile = %snapshot.active_profile_id,
            "Niri 前台窗口/Profile 已更新"
        );
        state.emit(LiveEvent::NiriChanged(snapshot));
    }
}

/// Re-evaluate the active profile against the current `app_id` (called after config edits).
pub async fn refresh_active_profile(state: &AppState) {
    let (wid, app_id, _title) = {
        let n = state.niri.read().await;
        (n.window_id, n.app_id.clone(), n.title.clone())
    };
    let (profile_id, profile_name) = {
        let cfg = state.config.read().await;
        match cfg.resolve_profile(&app_id) {
            Some(p) => (p.id.clone(), p.name.clone()),
            None => ("default".into(), "全局默认".into()),
        }
    };
    {
        let mut n = state.niri.write().await;
        n.window_id = wid;
        n.active_profile_id = profile_id;
        n.active_profile_name = profile_name;
    }
    let snapshot = state.niri.read().await.clone();
    state.emit(LiveEvent::NiriChanged(snapshot));
}

/// Execute a Niri action string (e.g. `"toggle-overview"` or `"focus-column-right"`).
pub async fn run_niri_action(action_cmd: &str) -> Result<()> {
    let parts: Vec<&str> = action_cmd.split_whitespace().collect();
    if parts.is_empty() {
        bail!("空的 Niri 动作");
    }
    let mut cmd = Command::new("niri");
    cmd.arg("msg").arg("action");
    for p in parts {
        cmd.arg(p);
    }
    let out = cmd.output().await.context("执行 niri msg action 失败")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("niri msg action 失败: {err}");
    }
    Ok(())
}

/// Continuously listen to `niri msg -j event-stream` and update focused window & active profile.
pub async fn run_niri_watcher(
    state: Arc<AppState>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        // Initial focused window query
        if let Ok(opt) = query_focused_window().await {
            match opt {
                Some((id, meta)) => update_focused_state(&state, Some(id), meta.app_id, meta.title).await,
                None => update_focused_state(&state, None, String::new(), String::new()).await,
            }
        }

        let mut child = match Command::new("niri")
            .args(["msg", "-j", "event-stream"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                warn!("启动 niri msg -j event-stream 失败: {e}");
                {
                    let mut n = state.niri.write().await;
                    n.connected = false;
                    n.last_error = Some(e.to_string());
                }
                tokio::select! {
                    _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
                    _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                }
                continue;
            }
        };

        info!("已连接 Niri IPC 事件流 (niri msg -j event-stream)");
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill().await;
            continue;
        };
        let mut lines = BufReader::new(stdout).lines();
        let mut windows: HashMap<u64, WindowMeta> = HashMap::new();
        let mut focused_id: Option<u64> = None;

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        let _ = child.kill().await;
                        return;
                    }
                }
                line_res = lines.next_line() => {
                    match line_res {
                        Ok(Some(line)) => {
                            let Ok(val) = serde_json::from_str::<Value>(&line) else {
                                continue;
                            };
                            if let Some(arr) = val.get("WindowsChanged").and_then(|v| v.get("windows")).and_then(|v| v.as_array()) {
                                windows.clear();
                                focused_id = None;
                                for w in arr {
                                    let Some(id) = w.get("id").and_then(|v| v.as_u64()) else { continue; };
                                    let meta = WindowMeta {
                                        app_id: w.get("app_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                        title: w.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                    };
                                    if w.get("is_focused").and_then(|v| v.as_bool()).unwrap_or(false) {
                                        focused_id = Some(id);
                                    }
                                    windows.insert(id, meta);
                                }
                                if let Some(fid) = focused_id {
                                    if let Some(m) = windows.get(&fid) {
                                        update_focused_state(&state, Some(fid), m.app_id.clone(), m.title.clone()).await;
                                    }
                                } else {
                                    update_focused_state(&state, None, String::new(), String::new()).await;
                                }
                            } else if let Some(w) = val.get("WindowOpenedOrChanged").and_then(|v| v.get("window")) {
                                if let Some(id) = w.get("id").and_then(|v| v.as_u64()) {
                                    let meta = WindowMeta {
                                        app_id: w.get("app_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                        title: w.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                    };
                                    let is_focused = w.get("is_focused").and_then(|v| v.as_bool()).unwrap_or(false);
                                    windows.insert(id, meta.clone());
                                    if is_focused || focused_id == Some(id) {
                                        focused_id = Some(id);
                                        update_focused_state(&state, Some(id), meta.app_id, meta.title).await;
                                    }
                                }
                            } else if let Some(id) = val.get("WindowClosed").and_then(|v| v.get("id")).and_then(|v| v.as_u64()) {
                                windows.remove(&id);
                                if focused_id == Some(id) {
                                    focused_id = None;
                                }
                            } else if let Some(fc) = val.get("WindowFocusChanged") {
                                focused_id = fc.get("id").and_then(|v| v.as_u64());
                                if let Some(fid) = focused_id {
                                    if let Some(m) = windows.get(&fid) {
                                        update_focused_state(&state, Some(fid), m.app_id.clone(), m.title.clone()).await;
                                    } else if let Ok(Some((qid, m))) = query_focused_window().await {
                                        windows.insert(qid, m.clone());
                                        update_focused_state(&state, Some(qid), m.app_id, m.title).await;
                                    }
                                } else {
                                    update_focused_state(&state, None, String::new(), String::new()).await;
                                }
                            }
                        }
                        Ok(None) | Err(_) => {
                            warn!("Niri IPC 事件流已断开，2 秒后重连");
                            break;
                        }
                    }
                }
            }
        }

        let _ = child.kill().await;
        {
            let mut n = state.niri.write().await;
            n.connected = false;
        }
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}
