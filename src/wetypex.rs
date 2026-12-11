//! Deep integration with `fcitx5-wetypex` voice input and microphone configuration.
//!
//! Confirmed local behavior of `fcitx5-wetypex`:
//! - Config lives at `~/.config/fcitx5/wetypex.json` (`0600` permissions).
//! - `voice_microphone` sets the `--target` argument for `pw-record`, allowing WeTypeX
//!   to capture directly from `voxmote-remote-mic` without changing the system default mic.
//! - Hold-to-talk shortcut defaults to `Ctrl+Win` (`voice_hold_key`, i.e. `Control+Super_L`);
//!   toggle shortcut defaults to `Ctrl+Win+Shift` (`voice_launch_key`, i.e. `Control+Super+Shift_L`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::audio::VIRTUAL_SOURCE_NAME;
use crate::config::{config_dir, VoiceMode};
use crate::keymap::parse_shortcut;
use crate::state::{
    now_ms, ActionLogEntry, AppState, AtvvCommand, AudioCommand, LiveEvent, VoiceTriggerSignal,
    WetypexStatus,
};
use crate::uinput_emitter::UinputEmitter;

pub const DEFAULT_HOLD_SHORTCUT: &str = "Ctrl+Win";
pub const DEFAULT_TOGGLE_SHORTCUT: &str = "Ctrl+Win+Shift";
/// Minimum settle time between releasing a previous hold session and pressing the next one
/// so `fcitx5-wetypex` finishes finalizing (`stop_to_final_ms` is typically ~110-240ms).
const BACK_TO_BACK_SETTLE_MS: u64 = 180;
/// Safety upper bound for how long `held_codes` may remain depressed without a stop event.
const MAX_HOLD_WATCHDOG_SECS: u64 = 60;

/// Cached subprocess + config-file snapshot of `fcitx5-wetypex` state.
#[derive(Debug, Clone, Default)]
pub struct WetypexProbe {
    pub installed: bool,
    pub fcitx5_active_im: String,
    pub voice_daemon_ok: bool,
    pub voice_state: String,
    pub voice_provider: String,
    pub voice_microphone: String,
    pub backup_exists: bool,
    pub hold_from_wetypex: String,
    pub toggle_from_wetypex: String,
}

pub fn wetypex_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("fcitx5/wetypex.json");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/fcitx5/wetypex.json")
}

pub fn wetypex_backup_path() -> PathBuf {
    config_dir().join("backups/wetypex-mic-backup.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MicBackupRecord {
    saved_at_ms: u64,
    had_key: bool,
    original_value: Option<Value>,
}

fn read_wetypex_json(path: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_wetypex_json_atomic(path: &Path, map: &serde_json::Map<String, Value>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing_mode = std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o600);

    let tmp = path.with_extension("json.voxmote.tmp");
    let content = serde_json::to_string_pretty(&Value::Object(map.clone()))?;
    std::fs::write(&tmp, format!("{content}\n"))
        .with_context(|| format!("写入临时 wetypex 配置失败: {}", tmp.display()))?;
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(existing_mode));
    std::fs::rename(&tmp, path)
        .with_context(|| format!("更新 wetypex 配置失败: {}", path.display()))?;
    Ok(())
}

/// Normalize Fcitx5 key expressions (e.g. `Control+Super_L`, array or string) into our shortcut string.
fn extract_shortcut_field(map: &serde_json::Map<String, Value>, key: &str, fallback: &str) -> String {
    match map.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        Some(Value::Array(arr)) => arr
            .first()
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| fallback.to_string()),
        _ => fallback.to_string(),
    }
}

/// Probe `fcitx5-wetypex` via config file & CLI tools (invoked only by `StatusCache` on startup / TTL refresh).
pub async fn probe_wetypex_live() -> WetypexProbe {
    let cfg_path = wetypex_config_path();
    let map = read_wetypex_json(&cfg_path);

    let voice_microphone = map
        .get("voice_microphone")
        .and_then(|v| v.as_str())
        .unwrap_or("自动检测")
        .to_string();
    let voice_provider = map
        .get("voice_provider")
        .and_then(|v| v.as_str())
        .unwrap_or("original")
        .to_string();

    let hold_from_wetypex = extract_shortcut_field(&map, "voice_hold_key", DEFAULT_HOLD_SHORTCUT);
    let toggle_from_wetypex =
        extract_shortcut_field(&map, "voice_launch_key", DEFAULT_TOGGLE_SHORTCUT);

    let installed = Path::new("/usr/bin/fcitx5-wetypex-voice").exists();

    let (fcitx5_active_im, (voice_daemon_ok, voice_state)) = tokio::join!(
        async {
            Command::new("fcitx5-remote")
                .arg("-n")
                .output()
                .await
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default()
        },
        async {
            if !installed {
                return (false, "not_installed".into());
            }
            match tokio::time::timeout(
                Duration::from_secs(2),
                Command::new("fcitx5-wetypex-voice").arg("status").output(),
            )
            .await
            {
                Ok(Ok(out)) if out.status.success() => {
                    let parsed: Value =
                        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
                    let ok = parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                    let st = parsed
                        .get("state")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                        .to_string();
                    (ok, st)
                }
                _ => (false, "unreachable".into()),
            }
        }
    );

    WetypexProbe {
        installed,
        fcitx5_active_im,
        voice_daemon_ok,
        voice_state,
        voice_provider,
        voice_microphone,
        backup_exists: wetypex_backup_path().exists(),
        hold_from_wetypex,
        toggle_from_wetypex,
    }
}

/// Zero-fork cached read of `fcitx5-wetypex` status from `AppState::status_cache`.
pub async fn inspect_status_cached(state: &AppState) -> WetypexStatus {
    let voice_cfg = state.config.read().await.voice.clone();
    let voice_active = *state.voice_session_active.read().await;
    state
        .status_cache
        .wetypex_snapshot(&voice_cfg, voice_active)
        .await
}

/// Bind `~/.config/fcitx5/wetypex.json`'s `voice_microphone` to `voxmote-remote-mic`.
/// Creates a backup of the original value before modifying.
pub fn bind_wetypex_microphone() -> Result<String> {
    let cfg_path = wetypex_config_path();
    let backup_path = wetypex_backup_path();
    bind_wetypex_microphone_at(&cfg_path, &backup_path)
}

pub fn bind_wetypex_microphone_at(cfg_path: &Path, backup_path: &Path) -> Result<String> {
    let mut map = read_wetypex_json(cfg_path);

    // Only write initial backup if we haven't already backed up the pre-VoxMote state
    if !backup_path.exists() {
        if let Some(parent) = backup_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let rec = MicBackupRecord {
            saved_at_ms: now_ms(),
            had_key: map.contains_key("voice_microphone"),
            original_value: map.get("voice_microphone").cloned(),
        };
        std::fs::write(backup_path, serde_json::to_string_pretty(&rec)?)?;
        // Also save a raw copy of wetypex.json if it existed
        if cfg_path.exists() {
            let raw_bak = backup_path.with_file_name("wetypex.json.orig");
            if !raw_bak.exists() {
                let _ = std::fs::copy(cfg_path, &raw_bak);
            }
        }
    }

    map.insert(
        "voice_microphone".into(),
        Value::String(VIRTUAL_SOURCE_NAME.into()),
    );
    write_wetypex_json_atomic(cfg_path, &map)?;
    info!(
        target = VIRTUAL_SOURCE_NAME,
        "已将 fcitx5-wetypex 语音麦克风绑定到 VoxMote Remote Mic"
    );
    Ok(VIRTUAL_SOURCE_NAME.into())
}

/// Restore `~/.config/fcitx5/wetypex.json`'s `voice_microphone` from backup.
pub fn restore_wetypex_microphone() -> Result<String> {
    let cfg_path = wetypex_config_path();
    let backup_path = wetypex_backup_path();
    restore_wetypex_microphone_at(&cfg_path, &backup_path)
}

pub fn restore_wetypex_microphone_at(cfg_path: &Path, backup_path: &Path) -> Result<String> {
    let mut map = read_wetypex_json(cfg_path);
    let restored_label = if backup_path.exists() {
        let raw = std::fs::read_to_string(backup_path)?;
        let rec: MicBackupRecord = serde_json::from_str(&raw)?;
        if rec.had_key {
            if let Some(val) = rec.original_value {
                let lbl = val.as_str().unwrap_or("已恢复原值").to_string();
                map.insert("voice_microphone".into(), val);
                lbl
            } else {
                map.remove("voice_microphone");
                "自动检测".into()
            }
        } else {
            map.remove("voice_microphone");
            "自动检测".into()
        }
    } else {
        map.remove("voice_microphone");
        "自动检测".into()
    };

    write_wetypex_json_atomic(cfg_path, &map)?;
    let _ = std::fs::remove_file(backup_path);
    info!(restored = %restored_label, "已恢复 fcitx5-wetypex 原麦克风配置");
    Ok(restored_label)
}

/// Pure state transition helper for whether a stop signal should release currently held keys.
/// Holding keys MUST ALWAYS be released on stop — never suppressed by a cooldown — otherwise
/// modifier keys like `Ctrl+Win` stay permanently stuck in the kernel/compositor!
pub fn should_release_held_on_stop(has_held_codes: bool) -> bool {
    has_held_codes
}

/// Computes remaining settle wait when a new ATVV start arrives right after a previous stop.
pub fn back_to_back_settle_delay(elapsed_since_stop: Duration) -> Option<Duration> {
    let min_gap = Duration::from_millis(BACK_TO_BACK_SETTLE_MS);
    min_gap.checked_sub(elapsed_since_stop).filter(|d| !d.is_zero())
}

/// Coordinates ATVV audio lifecycle and `fcitx5-wetypex` shortcut triggering (Hold or Toggle mode).
pub async fn run_voice_coordinator(
    state: Arc<AppState>,
    emitter: Arc<UinputEmitter>,
    mut rx: mpsc::Receiver<VoiceTriggerSignal>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut held_codes: Option<Vec<u16>> = None;
    let mut held_since: Option<Instant> = None;
    let mut toggle_active = false;
    let mut last_start_at = Instant::now() - Duration::from_secs(10);
    let mut last_stop_at = Instant::now() - Duration::from_secs(10);

    loop {
        // Only arm the safety watchdog when a hold shortcut is actively depressed (0 idle wakeups).
        let watchdog_fut = async {
            match held_since {
                Some(since) => {
                    let deadline = since + Duration::from_secs(MAX_HOLD_WATCHDOG_SECS);
                    let remain = deadline.saturating_duration_since(Instant::now());
                    tokio::time::sleep(remain).await;
                }
                None => std::future::pending::<()>().await,
            }
        };

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    if let Some(codes) = held_codes.take() {
                        let _ = emitter.release_combo(&codes);
                    }
                    break;
                }
            }
            _ = watchdog_fut => {
                if let Some(codes) = held_codes.take() {
                    warn!("语音快捷键按住超过 {}s 未收到释放信号，自动安全释放", MAX_HOLD_WATCHDOG_SECS);
                    let _ = emitter.release_combo_seq(&codes).await;
                    held_since = None;
                    last_stop_at = Instant::now();
                    *state.voice_session_active.write().await = false;
                    state.emit(LiveEvent::StatusChanged);
                }
            }
            Some(sig) = rx.recv() => {
                let voice_cfg = state.config.read().await.voice.clone();
                let wetypex_map = read_wetypex_json(&wetypex_config_path());
                let hold_expr = if !voice_cfg.hold_shortcut.trim().is_empty() {
                    voice_cfg.hold_shortcut.clone()
                } else {
                    extract_shortcut_field(&wetypex_map, "voice_hold_key", DEFAULT_HOLD_SHORTCUT)
                };
                let toggle_expr = if !voice_cfg.toggle_shortcut.trim().is_empty() {
                    voice_cfg.toggle_shortcut.clone()
                } else {
                    extract_shortcut_field(&wetypex_map, "voice_launch_key", DEFAULT_TOGGLE_SHORTCUT)
                };

                match sig {
                    VoiceTriggerSignal::ButtonVoicePressed { mode } => {
                        let effective = mode.unwrap_or(voice_cfg.mode);
                        match effective {
                            VoiceMode::Hold => {
                                if held_codes.is_none() && last_start_at.elapsed() > Duration::from_millis(180) {
                                    if let Some(wait) = back_to_back_settle_delay(last_stop_at.elapsed()) {
                                        tokio::time::sleep(wait).await;
                                    }
                                    let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                                    let _ = state.atvv_cmd_tx.try_send(AtvvCommand::OpenMic);
                                    if let Ok(codes) = parse_shortcut(&hold_expr) {
                                        if let Err(e) = emitter.press_combo_seq(&codes).await {
                                            warn!("按下语音快捷键失败 ({hold_expr}): {e:#}");
                                        } else {
                                            held_codes = Some(codes);
                                            held_since = Some(Instant::now());
                                            last_start_at = Instant::now();
                                            *state.voice_session_active.write().await = true;
                                            state.emit(LiveEvent::StatusChanged);
                                            info!(shortcut = %hold_expr, "按住说话开始 (evdev + ATVV)");
                                        }
                                    }
                                }
                            }
                            VoiceMode::Toggle => {
                                // Handled on ButtonVoiceTapped or release to avoid double toggle
                            }
                        }
                    }
                    VoiceTriggerSignal::ButtonVoiceReleased { mode } => {
                        let effective = mode.unwrap_or(voice_cfg.mode);
                        if effective == VoiceMode::Hold && should_release_held_on_stop(held_codes.is_some()) {
                            if let Some(codes) = held_codes.take() {
                                let _ = emitter.release_combo_seq(&codes).await;
                                held_since = None;
                                let _ = state.atvv_cmd_tx.try_send(AtvvCommand::CloseMic);
                                last_stop_at = Instant::now();
                                *state.voice_session_active.write().await = false;
                                state.emit(LiveEvent::StatusChanged);
                                info!("按住说话松开，已触发上屏");
                            }
                        }
                    }
                    VoiceTriggerSignal::ButtonVoiceTapped { mode } => {
                        let effective = mode.unwrap_or(voice_cfg.mode);
                        match effective {
                            VoiceMode::Toggle => {
                                if !toggle_active {
                                    let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                                    let _ = state.atvv_cmd_tx.try_send(AtvvCommand::OpenMic);
                                    if let Err(e) = emitter.tap_shortcut(&toggle_expr).await {
                                        warn!("触发切换语音快捷键失败 ({toggle_expr}): {e:#}");
                                    } else {
                                        toggle_active = true;
                                        last_start_at = Instant::now();
                                        *state.voice_session_active.write().await = true;
                                        state.emit(LiveEvent::StatusChanged);
                                        info!(shortcut = %toggle_expr, "切换式语音开始");
                                    }
                                } else {
                                    let _ = emitter.tap_shortcut(&toggle_expr).await;
                                    let _ = state.atvv_cmd_tx.try_send(AtvvCommand::CloseMic);
                                    toggle_active = false;
                                    last_stop_at = Instant::now();
                                    *state.voice_session_active.write().await = false;
                                    state.emit(LiveEvent::StatusChanged);
                                    info!(shortcut = %toggle_expr, "切换式语音结束并上屏");
                                }
                            }
                            VoiceMode::Hold => {
                                // Web UI simulated tap in Hold mode: toggle launch shortcut cleanly
                                if !toggle_active {
                                    let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                                    let _ = state.atvv_cmd_tx.try_send(AtvvCommand::OpenMic);
                                    if let Err(e) = emitter.tap_shortcut(&toggle_expr).await {
                                        warn!("触发语音快捷键失败 ({toggle_expr}): {e:#}");
                                    } else {
                                        toggle_active = true;
                                        last_start_at = Instant::now();
                                        *state.voice_session_active.write().await = true;
                                        state.emit(LiveEvent::StatusChanged);
                                        info!(shortcut = %toggle_expr, "Web 测试触发切换式语音开始");
                                    }
                                } else {
                                    let _ = emitter.tap_shortcut(&toggle_expr).await;
                                    let _ = state.atvv_cmd_tx.try_send(AtvvCommand::CloseMic);
                                    toggle_active = false;
                                    last_stop_at = Instant::now();
                                    *state.voice_session_active.write().await = false;
                                    state.emit(LiveEvent::StatusChanged);
                                    info!(shortcut = %toggle_expr, "Web 测试触发切换式语音结束");
                                }
                            }
                        }
                    }
                    VoiceTriggerSignal::RemoteAtvvStarted => {
                        if !voice_cfg.trigger_wetypex_on_atvv_audio {
                            debug!("已禁用 ATVV 自动联动 wetypex");
                            continue;
                        }
                        // Deduplicate if evdev already started the session moments ago
                        if held_codes.is_some() || toggle_active || last_start_at.elapsed() < Duration::from_millis(250) {
                            continue;
                        }
                        // Wait briefly when ATVV emits back-to-back STOP -> START (<1ms apart)
                        // so fcitx5-wetypex finishes tearing down the prior job before re-triggering.
                        if let Some(wait) = back_to_back_settle_delay(last_stop_at.elapsed()) {
                            tokio::time::sleep(wait).await;
                            // If a stop signal already arrived during the settle wait, skip pressing!
                            if !state.remote.read().await.streaming {
                                debug!("ATVV 语音流在等待间隔内已结束，跳过本次快捷键按下");
                                continue;
                            }
                        }
                        match voice_cfg.mode {
                            VoiceMode::Hold => {
                                if let Ok(codes) = parse_shortcut(&hold_expr) {
                                    if let Err(e) = emitter.press_combo_seq(&codes).await {
                                        warn!("ATVV 联动按下 {hold_expr} 失败: {e:#}");
                                    } else {
                                        held_codes = Some(codes);
                                        held_since = Some(Instant::now());
                                        last_start_at = Instant::now();
                                        *state.voice_session_active.write().await = true;
                                        state.emit(LiveEvent::StatusChanged);
                                        state.push_action_log(ActionLogEntry {
                                            timestamp_ms: now_ms(),
                                            source: "atvv".into(),
                                            button_id: "voice".into(),
                                            trigger: "hold_start".into(),
                                            profile_id: state.niri.read().await.active_profile_id.clone(),
                                            summary: format!("ATVV 语音流启动 → 按住 {hold_expr}"),
                                        }).await;
                                    }
                                }
                            }
                            VoiceMode::Toggle => {
                                if let Err(e) = emitter.tap_shortcut(&toggle_expr).await {
                                    warn!("ATVV 联动触发 {toggle_expr} 失败: {e:#}");
                                } else {
                                    toggle_active = true;
                                    last_start_at = Instant::now();
                                    *state.voice_session_active.write().await = true;
                                    state.emit(LiveEvent::StatusChanged);
                                }
                            }
                        }
                    }
                    VoiceTriggerSignal::RemoteAtvvStopped => {
                        if !voice_cfg.trigger_wetypex_on_atvv_audio {
                            continue;
                        }
                        // CRITICAL: Always release held_codes unconditionally so modifiers
                        // (e.g. Ctrl+Win) can NEVER stay stuck down!
                        if should_release_held_on_stop(held_codes.is_some()) {
                            if let Some(codes) = held_codes.take() {
                                let _ = emitter.release_combo_seq(&codes).await;
                                held_since = None;
                                last_stop_at = Instant::now();
                                *state.voice_session_active.write().await = false;
                                state.emit(LiveEvent::StatusChanged);
                                state.push_action_log(ActionLogEntry {
                                    timestamp_ms: now_ms(),
                                    source: "atvv".into(),
                                    button_id: "voice".into(),
                                    trigger: "hold_end".into(),
                                    profile_id: state.niri.read().await.active_profile_id.clone(),
                                    summary: "ATVV 语音流结束 → 松开快捷键上屏".into(),
                                }).await;
                            }
                        } else if toggle_active && last_stop_at.elapsed() >= Duration::from_millis(250) {
                            let _ = emitter.tap_shortcut(&toggle_expr).await;
                            toggle_active = false;
                            last_stop_at = Instant::now();
                            *state.voice_session_active.write().await = false;
                            state.emit(LiveEvent::StatusChanged);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wetypex_mic_bind_and_restore_preserves_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("wetypex.json");
        let bak = dir.path().join("backups/wetypex-mic-backup.json");

        std::fs::write(
            &cfg,
            r#"{"ai_assistant": false, "page_size": 5, "english_completion": true}"#,
        )
        .unwrap();

        let bound = bind_wetypex_microphone_at(&cfg, &bak).unwrap();
        assert_eq!(bound, VIRTUAL_SOURCE_NAME);
        assert!(bak.exists());

        let after_bind: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(after_bind["voice_microphone"], VIRTUAL_SOURCE_NAME);
        assert_eq!(after_bind["page_size"], 5);
        assert_eq!(after_bind["english_completion"], true);

        let restored = restore_wetypex_microphone_at(&cfg, &bak).unwrap();
        assert_eq!(restored, "自动检测");
        assert!(!bak.exists());

        let after_restore: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert!(after_restore.get("voice_microphone").is_none());
        assert_eq!(after_restore["page_size"], 5);
    }

    #[test]
    fn test_wetypex_mic_restore_existing_value() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("wetypex.json");
        let bak = dir.path().join("backups/wetypex-mic-backup.json");

        std::fs::write(&cfg, r#"{"voice_microphone": "alsa_input.pci-0000"}"#).unwrap();

        bind_wetypex_microphone_at(&cfg, &bak).unwrap();
        let restored = restore_wetypex_microphone_at(&cfg, &bak).unwrap();
        assert_eq!(restored, "alsa_input.pci-0000");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(after["voice_microphone"], "alsa_input.pci-0000");
    }

    #[test]
    fn test_stuck_modifier_prevention_and_back_to_back_settle() {
        assert!(should_release_held_on_stop(true));
        assert!(!should_release_held_on_stop(false));

        let wait = back_to_back_settle_delay(Duration::from_millis(2)).unwrap();
        assert!(wait >= Duration::from_millis(170));
        assert!(back_to_back_settle_delay(Duration::from_millis(300)).is_none());
    }
}
