//! Linux `evdev` remote input engine: auto-discovery, hotplug, exclusive grab,
//! capture mode, short-press / long-press / push-to-talk state machine, and action executor.

use anyhow::{Context, Result};
use evdev::{Device, EventType};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify};
use tracing::{debug, info, warn};

use crate::actions::execute_action;
use crate::atvv::disconnected_state_label;
use crate::config::{Action, ButtonBinding, VoiceMode};
use crate::keymap::keycode_name;
use crate::state::{
    now_ms, ActionLogEntry, AppState, AtvvCommand, CapturedKeyEvent, LiveEvent, VoiceTriggerSignal,
};
use crate::uinput_emitter::UinputEmitter;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvdevDeviceSummary {
    pub path: String,
    pub name: String,
    pub phys: String,
    pub uniq: String,
    pub vendor: u16,
    pub product: u16,
    pub bus_type: u16,
    pub is_likely_remote: bool,
}

/// Check if an evdev device matches a Google Chromecast G9N9N (`18d1:9450`) or Android TV BLE remote.
#[allow(clippy::too_many_arguments)]
pub fn is_matching_remote(
    name: &str,
    uniq: &str,
    vendor: u16,
    product: u16,
    bus_type: u16,
    configured_name: &str,
    configured_mac: &str,
    connected_bt_mac: Option<&str>,
) -> bool {
    // Skip our own virtual uinput device to prevent feedback loops!
    if name.contains("VoxMote Virtual Deck") {
        return false;
    }

    if !configured_name.trim().is_empty() {
        return name
            .to_ascii_lowercase()
            .contains(&configured_name.trim().to_ascii_lowercase());
    }

    let uniq_norm = uniq.trim().to_ascii_lowercase();
    if !configured_mac.trim().is_empty()
        && !uniq_norm.is_empty()
        && uniq_norm == configured_mac.trim().to_ascii_lowercase()
    {
        return true;
    }
    if let Some(bt_mac) = connected_bt_mac {
        if !bt_mac.is_empty() && uniq_norm == bt_mac.to_ascii_lowercase() {
            return true;
        }
    }

    // Google Chromecast Voice Remote (G9N9N): Google 0x18d1:0x9450 over Bluetooth (bus 0x0005)
    if vendor == 0x18d1 && product == 0x9450 {
        return true;
    }

    // Heuristic for Bluetooth (bus 0x0005) TV / Voice remotes
    if bus_type == 0x0005 {
        let lower = name.to_ascii_lowercase();
        if lower.contains("chromecast")
            || lower.contains("google tv")
            || lower.contains("sabrina")
            || lower.contains("g9n9n")
            || lower.contains("android tv")
            || lower.contains("remote")
            || lower.contains("g20")
            || lower.contains("rc_")
        {
            return true;
        }
    }

    false
}

/// Enumerate all readable `/dev/input/event*` devices for UI diagnostics.
pub fn list_evdev_devices(
    configured_name: &str,
    configured_mac: &str,
    connected_bt_mac: Option<&str>,
) -> Vec<EvdevDeviceSummary> {
    let mut out = Vec::new();
    for (path, dev) in evdev::enumerate() {
        let name = dev.name().unwrap_or("").to_string();
        let phys = dev.physical_path().unwrap_or("").to_string();
        let uniq = dev.unique_name().unwrap_or("").to_string();
        let id = dev.input_id();
        let vendor = id.vendor();
        let product = id.product();
        let bus_type = id.bus_type().0;
        let is_likely_remote = is_matching_remote(
            &name,
            &uniq,
            vendor,
            product,
            bus_type,
            configured_name,
            configured_mac,
            connected_bt_mac,
        );
        out.push(EvdevDeviceSummary {
            path: path.display().to_string(),
            name,
            phys,
            uniq,
            vendor,
            product,
            bus_type,
            is_likely_remote,
        });
    }
    out.sort_by(|a, b| {
        b.is_likely_remote
            .cmp(&a.is_likely_remote)
            .then(a.path.cmp(&b.path))
    });
    out
}

/// Returns true if an evdev device supports actual keyboard/remote keys (excluding pure mouse button devices).
fn has_remote_keyboard_keys(dev: &Device) -> bool {
    let Some(keys) = dev.supported_keys() else {
        return false;
    };
    keys.iter().any(|k| {
        let c = k.code();
        // Exclude pure mouse/gamepad buttons (0x110..=0x13F / 272..=319)
        !(272..=319).contains(&c)
    })
}

fn find_remote_evdevs(
    configured_name: &str,
    configured_mac: &str,
    connected_bt_mac: Option<&str>,
) -> Vec<(PathBuf, Device, String)> {
    let mut found = Vec::new();
    for (path, dev) in evdev::enumerate() {
        let name = dev.name().unwrap_or("").to_string();
        let uniq = dev.unique_name().unwrap_or("").to_string();
        let id = dev.input_id();
        if is_matching_remote(
            &name,
            &uniq,
            id.vendor(),
            id.product(),
            id.bus_type().0,
            configured_name,
            configured_mac,
            connected_bt_mac,
        ) && dev.supported_events().contains(EventType::KEY)
            && has_remote_keyboard_keys(&dev)
        {
            found.push((path, dev, name));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Debounce window for duplicate BLE HID button triggers (e.g. dual KEY_BACK + KEY_ESC
/// or rapid BLE bounce observed 7-11ms apart on Chromecast remotes).
const BUTTON_DEBOUNCE_MS: u64 = 45;

/// Returns true if a button trigger should be suppressed because the same button just fired.
pub fn should_debounce_button(last_fired: Option<Instant>, now: Instant) -> bool {
    match last_fired {
        Some(prev) => now.saturating_duration_since(prev) < Duration::from_millis(BUTTON_DEBOUNCE_MS),
        None => false,
    }
}

/// Per-key press tracking state for short-press / long-press / push-to-talk resolution.
#[derive(Debug, Clone)]
pub struct ActivePress {
    pub button_id: String,
    pub profile_id: String,
    pub binding: ButtonBinding,
    pub is_voice_hold: bool,
    pub long_fired: bool,
    pub press_seq: u64,
}

/// Determine whether a binding should behave as immediate push-to-talk (hold) on press/release.
pub fn is_voice_hold_binding(binding: &ButtonBinding, global_voice_mode: VoiceMode) -> bool {
    match &binding.short_press {
        Action::VoiceInput { mode } => mode.unwrap_or(global_voice_mode) == VoiceMode::Hold,
        _ => false,
    }
}

async fn resolve_current_binding(state: &AppState, button_id: &str) -> (String, ButtonBinding, VoiceMode, u64) {
    let app_id = state.niri.read().await.app_id.clone();
    let cfg = state.config.read().await;
    let profile = cfg.resolve_profile(&app_id);
    let profile_id = profile.map(|p| p.id.clone()).unwrap_or_else(|| "default".into());
    let binding = profile
        .and_then(|p| p.bindings.get(button_id))
        .cloned()
        .unwrap_or_default();
    (profile_id, binding, cfg.voice.mode, cfg.device.long_press_ms)
}

async fn update_attached_evdev_status(
    state: &AppState,
    attached: &Mutex<HashMap<PathBuf, (String, bool)>>,
) {
    let guard = attached.lock().await;
    let mut paths: Vec<String> = guard.keys().map(|p| p.display().to_string()).collect();
    paths.sort();
    let mut names: Vec<String> = guard.values().map(|(n, _)| n.clone()).collect();
    names.sort();
    names.dedup();
    let any_grabbed = guard.values().any(|(_, g)| *g);
    drop(guard);

    {
        let mut r = state.remote.write().await;
        if paths.is_empty() {
            r.evdev_path = None;
            r.evdev_name = None;
            r.evdev_grabbed = false;
        } else {
            r.evdev_path = Some(paths.join(", "));
            r.evdev_name = Some(names.join(", "));
            r.evdev_grabbed = any_grabbed;
        }
        if !r.connected {
            r.state_label = disconnected_state_label(r.evdev_path.is_some()).into();
        }
    }
    state.emit(LiveEvent::StatusChanged);
}

async fn run_device_loop(
    state: Arc<AppState>,
    emitter: Arc<UinputEmitter>,
    attached: Arc<Mutex<HashMap<PathBuf, (String, bool)>>>,
    path: PathBuf,
    mut dev: Device,
    dev_name: String,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let want_grab = state.config.read().await.device.exclusive_grab;
    let mut grabbed = if want_grab {
        match dev.grab() {
            Ok(()) => {
                info!(path = %path.display(), name = %dev_name, "已独占抓取遥控器 evdev 设备");
                true
            }
            Err(e) => {
                warn!(path = %path.display(), "独占抓取 evdev 失败，继续以非独占模式监听: {e}");
                false
            }
        }
    } else {
        false
    };

    attached
        .lock()
        .await
        .insert(path.clone(), (dev_name.clone(), grabbed));
    update_attached_evdev_status(&state, &attached).await;

    // Wake ATVV discovery immediately if HID attached before ATVV connected (e.g. wake from sleep
    // or Bluetooth adapter recovery) so voice channel restores without waiting for the poll timer.
    if !state.remote.read().await.connected {
        let _ = state.atvv_cmd_tx.try_send(AtvvCommand::WakeProbe);
    }

    let mut stream = dev
        .into_event_stream()
        .context("创建 evdev 异步事件流失败")?;
    let active_presses: Arc<Mutex<HashMap<u16, ActivePress>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let last_button_fire: Arc<Mutex<HashMap<String, Instant>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut seq_counter: u64 = 0;
    let mut config_rev_rx = state.config_rev_tx.subscribe();

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            Ok(()) = config_rev_rx.changed() => {
                let desired_grab = state.config.read().await.device.exclusive_grab;
                if desired_grab != grabbed {
                    let res = if desired_grab {
                        stream.device_mut().grab()
                    } else {
                        stream.device_mut().ungrab()
                    };
                    match res {
                        Ok(()) => {
                            grabbed = desired_grab;
                            info!(path = %path.display(), grabbed, "已动态更新 evdev 独占抓取状态");
                            attached
                                .lock()
                                .await
                                .insert(path.clone(), (dev_name.clone(), grabbed));
                            update_attached_evdev_status(&state, &attached).await;
                        }
                        Err(e) => {
                            warn!(path = %path.display(), desired_grab, "动态更新 evdev 独占抓取失败: {e}");
                        }
                    }
                }
            }
            ev_res = stream.next_event() => {
                let ev = match ev_res {
                    Ok(e) => e,
                    Err(e) => {
                        info!(path = %path.display(), "遥控器 evdev 设备已断开: {e}");
                        break;
                    }
                };
                if ev.event_type() != EventType::KEY {
                    continue;
                }
                let code = ev.code();
                let value = ev.value(); // 1=press, 0=release, 2=repeat

                let code_map = state.config.read().await.effective_code_map();
                let mapped_button = code_map.get(&code).cloned();

                // Capture mode intercepts keys and streams them to Web UI without running actions
                if *state.capture_mode.read().await {
                    if value == 1 || value == 0 {
                        info!(
                            path = %path.display(),
                            code,
                            key = %keycode_name(code),
                            value,
                            mapped = ?mapped_button,
                            "捕获模式收到遥控器按键"
                        );
                        state.push_capture_event(CapturedKeyEvent {
                            timestamp_ms: now_ms(),
                            device_path: path.display().to_string(),
                            device_name: dev_name.clone(),
                            code,
                            key_name: keycode_name(code),
                            mapped_button,
                            value,
                        }).await;
                    }
                    continue;
                }

                let Some(button_id) = mapped_button else {
                    if value == 1 {
                        let kname = keycode_name(code);
                        info!(path = %path.display(), code, key = %kname, "收到未映射的遥控器按键（可在 Web UI 按键捕获页绑定）");
                        let pf_id = state.niri.read().await.active_profile_id.clone();
                        state.push_action_log(ActionLogEntry {
                            timestamp_ms: now_ms(),
                            source: "evdev".into(),
                            button_id: format!("key_{code}"),
                            trigger: "unmapped".into(),
                            profile_id: pf_id,
                            summary: format!("未映射键码 {code} ({kname}) — 可在“蓝牙配对与按键捕获”页绑定"),
                        }).await;
                    }
                    continue;
                };

                // Emit live physical button depression/release state for 1:1 Web remote feedback
                if value == 1 || value == 0 {
                    state.emit(LiveEvent::ButtonActivity {
                        button_id: button_id.clone(),
                        pressed: value == 1,
                    });
                }

                if value == 1 {
                    let (profile_id, binding, voice_mode, long_press_ms) =
                        resolve_current_binding(&state, &button_id).await;

                    if is_voice_hold_binding(&binding, voice_mode) {
                        seq_counter += 1;
                        active_presses.lock().await.insert(
                            code,
                            ActivePress {
                                button_id: button_id.clone(),
                                profile_id: profile_id.clone(),
                                binding: binding.clone(),
                                is_voice_hold: true,
                                long_fired: false,
                                press_seq: seq_counter,
                            },
                        );
                        let _ = state.voice_tx.try_send(VoiceTriggerSignal::ButtonVoicePressed {
                            mode: Some(VoiceMode::Hold),
                        });
                        state.push_action_log(ActionLogEntry {
                            timestamp_ms: now_ms(),
                            source: "evdev".into(),
                            button_id,
                            trigger: "hold_start".into(),
                            profile_id,
                            summary: "按住语音键 → 启动语音输入".into(),
                        }).await;
                        continue;
                    }

                    // No long press configured -> execute immediately on press for crisp responsiveness
                    let has_long = binding
                        .long_press
                        .as_ref()
                        .is_some_and(|a| !matches!(a, Action::None));

                    if !has_long {
                        let now = Instant::now();
                        {
                            let mut map = last_button_fire.lock().await;
                            if should_debounce_button(map.get(&button_id).copied(), now) {
                                debug!(button = %button_id, code, "忽略防抖窗口内的重复按键");
                                continue;
                            }
                            map.insert(button_id.clone(), now);
                        }
                        let st = state.clone();
                        let em = emitter.clone();
                        let act = binding.short_press.clone();
                        tokio::spawn(async move {
                            if let Err(e) = execute_action(
                                &st,
                                &em,
                                "evdev",
                                &button_id,
                                "short_press",
                                &profile_id,
                                &act,
                            )
                            .await
                            {
                                warn!("执行短按动作失败: {e:#}");
                            }
                        });
                    } else {
                        seq_counter += 1;
                        let my_seq = seq_counter;
                        let long_act = binding.long_press.clone().unwrap();
                        active_presses.lock().await.insert(
                            code,
                            ActivePress {
                                button_id: button_id.clone(),
                                profile_id: profile_id.clone(),
                                binding,
                                is_voice_hold: false,
                                long_fired: false,
                                press_seq: my_seq,
                            },
                        );
                        let presses_ref = active_presses.clone();
                        let st = state.clone();
                        let em = emitter.clone();
                        let delay = Duration::from_millis(long_press_ms.clamp(180, 3000));
                        tokio::spawn(async move {
                            tokio::time::sleep(delay).await;
                            let should_fire = {
                                let mut map = presses_ref.lock().await;
                                if let Some(entry) = map.get_mut(&code) {
                                    if entry.press_seq == my_seq && !entry.long_fired {
                                        entry.long_fired = true;
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            };
                            if should_fire {
                                if let Err(e) = execute_action(
                                    &st,
                                    &em,
                                    "evdev",
                                    &button_id,
                                    "long_press",
                                    &profile_id,
                                    &long_act,
                                )
                                .await
                                {
                                    warn!("执行长按动作失败: {e:#}");
                                }
                            }
                        });
                    }
                } else if value == 0 {
                    let entry_opt = active_presses.lock().await.remove(&code);
                    if let Some(entry) = entry_opt {
                        if entry.is_voice_hold {
                            let _ = state.voice_tx.try_send(VoiceTriggerSignal::ButtonVoiceReleased {
                                mode: Some(VoiceMode::Hold),
                            });
                            state.push_action_log(ActionLogEntry {
                                timestamp_ms: now_ms(),
                                source: "evdev".into(),
                                button_id: entry.button_id,
                                trigger: "hold_end".into(),
                                profile_id: entry.profile_id,
                                summary: "松开语音键 → 结束语音并上屏".into(),
                            }).await;
                        } else if !entry.long_fired {
                            let now = Instant::now();
                            {
                                let mut map = last_button_fire.lock().await;
                                if should_debounce_button(map.get(&entry.button_id).copied(), now) {
                                    debug!(button = %entry.button_id, code, "忽略防抖窗口内的重复短按释放");
                                    continue;
                                }
                                map.insert(entry.button_id.clone(), now);
                            }
                            let st = state.clone();
                            let em = emitter.clone();
                            tokio::spawn(async move {
                                if let Err(e) = execute_action(
                                    &st,
                                    &em,
                                    "evdev",
                                    &entry.button_id,
                                    "short_press",
                                    &entry.profile_id,
                                    &entry.binding.short_press,
                                )
                                .await
                                {
                                    warn!("执行短按动作失败: {e:#}");
                                }
                            });
                        }
                    }
                }
            }
        }
    }

    attached.lock().await.remove(&path);
    update_attached_evdev_status(&state, &attached).await;
    Ok(())
}

/// Top-level resilient evdev watcher loop with event-driven wakeup and automatic hotplug reconnection.
pub async fn run_input_engine(
    state: Arc<AppState>,
    emitter: Arc<UinputEmitter>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let active_paths: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    let attached: Arc<Mutex<HashMap<PathBuf, (String, bool)>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let rescan_notify = Arc::new(Notify::new());
    let mut bt_rx = state.bt_connected_tx.subscribe();
    let mut cfg_rx = state.config_rev_tx.subscribe();

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let (cfg_name, cfg_mac) = {
            let cfg = state.config.read().await;
            (
                cfg.device.evdev_name_match.clone(),
                cfg.device.bluetooth_mac.clone(),
            )
        };
        let bt_mac = state.remote.read().await.address.clone();

        for (path, dev, name) in find_remote_evdevs(&cfg_name, &cfg_mac, bt_mac.as_deref()) {
            let newly_added = active_paths.lock().await.insert(path.clone());
            if !newly_added {
                continue;
            }
            info!(path = %path.display(), name = %name, "发现蓝牙遥控器 evdev 键盘设备，启动按键映射引擎");
            let st = state.clone();
            let em = emitter.clone();
            let att = attached.clone();
            let ap = active_paths.clone();
            let notify = rescan_notify.clone();
            let srx = shutdown_rx.clone();
            let p_clone = path.clone();
            tokio::spawn(async move {
                if let Err(e) = run_device_loop(st, em, att, p_clone.clone(), dev, name, srx).await {
                    warn!(path = %p_clone.display(), "evdev 监听会话结束: {e:#}");
                }
                ap.lock().await.remove(&p_clone);
                notify.notify_one();
            });
        }

        // When attached, sleep 30s (woken instantly on disconnect, BT reconnect, or config change).
        // When detached, check every 4s or wake immediately when BlueZ connects.
        let wait_dur = if active_paths.lock().await.is_empty() {
            Duration::from_secs(4)
        } else {
            Duration::from_secs(30)
        };

        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            _ = rescan_notify.notified() => {}
            Ok(()) = bt_rx.changed() => {
                // Brief settle for Linux hid-generic to create /dev/input/event* after BLE connect
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
            Ok(()) = cfg_rx.changed() => {}
            _ = tokio::time::sleep(wait_dur) => {}
        }
    }
    info!("evdev 按键映射引擎已退出");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_matching_remote_g9n9n_and_filters_self() {
        assert!(is_matching_remote(
            "Chromecast Remote",
            "aa:bb:cc:dd:ee:ff",
            0x18d1,
            0x9450,
            0x0005,
            "",
            "",
            None
        ));
        assert!(is_matching_remote(
            "Unknown HID",
            "aa:bb:cc:dd:ee:ff",
            0x0000,
            0x0000,
            0x0005,
            "",
            "AA:BB:CC:DD:EE:FF",
            None
        ));
        assert!(!is_matching_remote(
            "VoxMote Virtual Deck",
            "",
            0x18d1,
            0x9450,
            0x0005,
            "",
            "",
            None
        ));
        assert!(!is_matching_remote(
            "AT Translated Set 2 keyboard",
            "",
            0x0001,
            0x0001,
            0x0011,
            "",
            "",
            None
        ));
    }

    #[test]
    fn test_voice_hold_detection() {
        let b_default = ButtonBinding {
            label: None,
            short_press: Action::VoiceInput { mode: None },
            long_press: None,
        };
        assert!(is_voice_hold_binding(&b_default, VoiceMode::Hold));
        assert!(!is_voice_hold_binding(&b_default, VoiceMode::Toggle));

        let b_override = ButtonBinding {
            label: None,
            short_press: Action::VoiceInput {
                mode: Some(VoiceMode::Toggle),
            },
            long_press: None,
        };
        assert!(!is_voice_hold_binding(&b_override, VoiceMode::Hold));
    }

    #[test]
    fn test_button_debounce_suppresses_ble_double_fire() {
        let t0 = Instant::now();
        assert!(!should_debounce_button(None, t0));
        assert!(should_debounce_button(Some(t0), t0 + Duration::from_millis(10)));
        assert!(!should_debounce_button(Some(t0), t0 + Duration::from_millis(60)));
    }
}
