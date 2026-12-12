pub mod adpcm;
pub mod protocol;

use anyhow::{bail, Context, Result};
use bluer::gatt::remote::{Characteristic, CharacteristicWriteRequest};
use bluer::gatt::WriteOp;
use bluer::{Adapter, Address, Device, Session, SessionEvent};
use futures::StreamExt;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time;
use tracing::{debug, info, warn};

use crate::atvv::adpcm::AudioPostProcessor;
use crate::atvv::protocol::{
    build_get_caps_cmd, parse_caps_resp, AtvvProtocol, AudioStopReason, CtlEvent,
    ATVV_CTL_CHAR_UUID, ATVV_RX_CHAR_UUID, ATVV_SERVICE_UUID, ATVV_TX_CHAR_UUID,
    BATTERY_LEVEL_CHAR_UUID, BATTERY_SERVICE_UUID,
};
use crate::state::{
    AppState, AtvvCommand, AudioCommand, BluetoothDeviceInfo, LiveEvent, VoiceTriggerSignal,
};

const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(12);
const FRAME_IDLE_TIMEOUT: Duration = Duration::from_secs(3);
const FALLBACK_CONN_CHECK_INTERVAL: Duration = Duration::from_secs(20);
const BATTERY_POLL_INTERVAL: Duration = Duration::from_secs(180);

/// Check whether a BlueZ device looks like an ATVV voice remote (by UUID or known name).
fn looks_like_remote_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("chromecast")
        || lower.contains("google tv")
        || lower.contains("sabrina")
        || lower.contains("g9n9n")
        || lower.contains("android tv")
        || lower.contains("atv")
        || lower.contains("remote")
        || lower.contains("rc_")
        || lower.contains("g20")
}

async fn device_has_atvv_uuid(dev: &Device) -> bool {
    if let Ok(Some(uuids)) = dev.uuids().await {
        if uuids.contains(&ATVV_SERVICE_UUID) {
            return true;
        }
    }
    false
}

/// Normalize and deduplicate BlueZ adapter names deterministically (e.g. `["hci1", "hci0"]` -> `["hci0", "hci1"]`).
pub fn select_preferred_adapter_names(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = names
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Deduplicate Bluetooth devices observed across multiple adapters, keeping the healthiest entry
/// (preferring connected > paired > ATVV > strongest RSSI) and sorting remotes first.
pub fn dedup_bluetooth_devices(devices: Vec<BluetoothDeviceInfo>) -> Vec<BluetoothDeviceInfo> {
    let mut by_addr: HashMap<String, BluetoothDeviceInfo> = HashMap::new();
    for dev in devices {
        let key = dev.address.to_ascii_uppercase();
        match by_addr.get(&key) {
            Some(existing) => {
                let replace = (
                    dev.connected,
                    dev.paired,
                    dev.is_atvv,
                    dev.rssi.unwrap_or(-120),
                ) > (
                    existing.connected,
                    existing.paired,
                    existing.is_atvv,
                    existing.rssi.unwrap_or(-120),
                );
                if replace {
                    by_addr.insert(key, dev);
                }
            }
            None => {
                by_addr.insert(key, dev);
            }
        }
    }

    let mut list: Vec<BluetoothDeviceInfo> = by_addr.into_values().collect();
    // Sort: ATVV/remotes first, then connected, then paired, then strongest RSSI
    list.sort_by(|a, b| {
        b.is_atvv
            .cmp(&a.is_atvv)
            .then(b.is_likely_remote.cmp(&a.is_likely_remote))
            .then(b.connected.cmp(&a.connected))
            .then(b.paired.cmp(&a.paired))
            .then(b.rssi.unwrap_or(-120).cmp(&a.rssi.unwrap_or(-120)))
            .then(a.address.cmp(&b.address))
    });
    list
}

/// Retry delay for ATVV reconnection: fast bounded backoff on transient GATT handshake errors,
/// relaxed 5s idle interval when waiting for a sleeping remote.
pub fn next_retry_delay(consecutive_failures: u32) -> Duration {
    match consecutive_failures {
        0 => Duration::from_secs(5),
        1 => Duration::from_secs(1),
        2 => Duration::from_secs(2),
        3 => Duration::from_secs(4),
        _ => Duration::from_secs(5),
    }
}

/// Returns true if an `AdapterRemoved` BlueZ event invalidates the currently active ATVV session.
pub fn should_break_session_on_adapter_removed(active_adapter: &str, removed_adapter: &str) -> bool {
    !active_adapter.is_empty() && active_adapter == removed_adapter
}

/// Human-readable disconnected status label distinguishing HID-only vs completely offline.
pub fn disconnected_state_label(has_evdev: bool) -> &'static str {
    if has_evdev {
        "按键已连 · 等待 ATVV 语音通道重连"
    } else {
        "等待蓝牙遥控器连接"
    }
}

/// Enumerate all currently live BlueZ adapters on the D-Bus session.
/// Always queries `session.adapter_names()` dynamically so HCI re-enumeration
/// (e.g. `hci0` -> `hci1` after firmware crash/reset or suspend/resume) is picked up immediately.
async fn all_active_adapters(session: &Session) -> Result<Vec<(String, Adapter)>> {
    let raw_names = session
        .adapter_names()
        .await
        .context("查询 BlueZ 蓝牙适配器列表失败")?;
    let names = select_preferred_adapter_names(&raw_names);
    let mut adapters = Vec::with_capacity(names.len());
    for name in names {
        if let Ok(adapter) = session.adapter(&name) {
            adapters.push((name, adapter));
        }
    }
    Ok(adapters)
}

async fn pick_scan_adapter(session: &Session) -> Result<Adapter> {
    let adapters = all_active_adapters(session).await?;
    for (_, adapter) in &adapters {
        if adapter.is_powered().await.unwrap_or(false) {
            return Ok(adapter.clone());
        }
    }
    if let Some((_, first)) = adapters.into_iter().next() {
        return Ok(first);
    }
    session
        .default_adapter()
        .await
        .context("未找到可用的蓝牙适配器")
}

/// List all known BlueZ devices (paired or recently discovered) across all active adapters.
pub async fn list_bluetooth_devices() -> Result<Vec<BluetoothDeviceInfo>> {
    let session = Session::new()
        .await
        .context("无法连接 BlueZ D-Bus (请确认 bluetooth.service 正在运行)")?;
    let adapters = all_active_adapters(&session).await?;
    if adapters.is_empty() {
        bail!("未找到可用的蓝牙适配器");
    }

    let mut list = Vec::new();
    for (_, adapter) in adapters {
        let Ok(addrs) = adapter.device_addresses().await else {
            continue;
        };
        for addr in addrs {
            let Ok(dev) = adapter.device(addr) else {
                continue;
            };
            let name = dev.name().await.ok().flatten().unwrap_or_default();
            let alias = dev
                .alias()
                .await
                .ok()
                .unwrap_or_else(|| addr.to_string());
            let paired = dev.is_paired().await.unwrap_or(false);
            let trusted = dev.is_trusted().await.unwrap_or(false);
            let connected = dev.is_connected().await.unwrap_or(false);
            let rssi = dev.rssi().await.ok().flatten();
            let battery = dev.battery_percentage().await.ok().flatten();
            let is_atvv = device_has_atvv_uuid(&dev).await;
            let is_likely_remote =
                is_atvv || looks_like_remote_name(&name) || looks_like_remote_name(&alias);

            // Skip unnamed non-paired BLE noise during scans unless it has ATVV UUID
            if !paired && name.is_empty() && !is_atvv {
                continue;
            }

            list.push(BluetoothDeviceInfo {
                address: addr.to_string(),
                name,
                alias,
                paired,
                trusted,
                connected,
                rssi,
                battery,
                is_atvv,
                is_likely_remote,
            });
        }
    }

    Ok(dedup_bluetooth_devices(list))
}

/// Start a timed BLE discovery scan via BlueZ D-Bus (auto-stops after `duration_secs`).
pub async fn start_bluetooth_scan(state: Arc<AppState>, duration_secs: u64) -> Result<()> {
    {
        let scanning = *state.bluetooth_scanning.read().await;
        if scanning {
            return Ok(());
        }
    }
    let session = Session::new()
        .await
        .context("无法连接 BlueZ D-Bus")?;
    let adapter = pick_scan_adapter(&session).await?;
    if !adapter.is_powered().await.unwrap_or(false) {
        let _ = adapter.set_powered(true).await;
    }

    let mut discover = adapter
        .discover_devices()
        .await
        .context("启动 BlueZ 扫描失败")?;

    *state.bluetooth_scanning.write().await = true;
    state.emit(LiveEvent::BluetoothUpdated);

    let dur = Duration::from_secs(duration_secs.clamp(5, 45));
    tokio::spawn(async move {
        let deadline = time::Instant::now() + dur;
        loop {
            if !*state.bluetooth_scanning.read().await {
                break;
            }
            let remain = deadline.saturating_duration_since(time::Instant::now());
            if remain.is_zero() {
                break;
            }
            match time::timeout(remain.min(Duration::from_millis(700)), discover.next()).await {
                Ok(Some(_ev)) => {
                    state.emit(LiveEvent::BluetoothUpdated);
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        drop(discover);
        *state.bluetooth_scanning.write().await = false;
        state.emit(LiveEvent::BluetoothUpdated);
        info!("蓝牙扫描已结束");
    });

    info!(seconds = duration_secs, "已启动 BlueZ D-Bus 设备扫描");
    Ok(())
}

pub async fn stop_bluetooth_scan(state: Arc<AppState>) {
    *state.bluetooth_scanning.write().await = false;
    state.emit(LiveEvent::BluetoothUpdated);
}

/// Pair, trust, and connect a Bluetooth device by MAC address via BlueZ D-Bus.
pub async fn pair_and_connect_device(address_str: &str) -> Result<BluetoothDeviceInfo> {
    let addr = Address::from_str(address_str.trim())
        .with_context(|| format!("无效的蓝牙 MAC 地址: {address_str}"))?;
    let session = Session::new()
        .await
        .context("无法连接 BlueZ D-Bus")?;
    let adapters = all_active_adapters(&session).await?;
    if adapters.is_empty() {
        bail!("未找到可用蓝牙适配器");
    }

    let mut chosen_adapter = None;
    for (_, adapter) in &adapters {
        if let Ok(addrs) = adapter.device_addresses().await {
            if addrs.contains(&addr) {
                chosen_adapter = Some(adapter.clone());
                break;
            }
        }
    }
    let adapter = match chosen_adapter {
        Some(a) => a,
        None => pick_scan_adapter(&session).await?,
    };
    if !adapter.is_powered().await.unwrap_or(false) {
        adapter.set_powered(true).await?;
    }

    let dev = adapter
        .device(addr)
        .with_context(|| format!("未找到蓝牙设备 {addr}，请先开启扫描"))?;

    if !dev.is_paired().await.unwrap_or(false) {
        info!(%addr, "正在通过 BlueZ D-Bus 配对遥控器...");
        dev.pair()
            .await
            .with_context(|| format!("配对设备 {addr} 失败（请确保遥控器正处于配对闪烁状态）"))?;
    }

    if !dev.is_trusted().await.unwrap_or(false) {
        dev.set_trusted(true)
            .await
            .with_context(|| format!("设置信任设备 {addr} 失败"))?;
    }

    if !dev.is_connected().await.unwrap_or(false) {
        info!(%addr, "正在连接蓝牙设备...");
        dev.connect()
            .await
            .with_context(|| format!("连接设备 {addr} 失败"))?;
    }

    let name = dev.name().await.ok().flatten().unwrap_or_default();
    let alias = dev.alias().await.ok().unwrap_or_else(|| addr.to_string());
    let is_atvv = device_has_atvv_uuid(&dev).await;
    Ok(BluetoothDeviceInfo {
        address: addr.to_string(),
        name: name.clone(),
        alias: alias.clone(),
        paired: dev.is_paired().await.unwrap_or(false),
        trusted: dev.is_trusted().await.unwrap_or(false),
        connected: dev.is_connected().await.unwrap_or(false),
        rssi: dev.rssi().await.ok().flatten(),
        battery: dev.battery_percentage().await.ok().flatten(),
        is_atvv,
        is_likely_remote: is_atvv || looks_like_remote_name(&name) || looks_like_remote_name(&alias),
    })
}

/// Write an ATVV command to the TX characteristic using the characteristic's supported write mode.
/// G9N9N TX characteristic (`AB5E0002`) is write-without-response only; using `WriteOp::Request`
/// fails with `NotPermitted`.
async fn write_atvv_tx(tx: &Characteristic, data: &[u8]) -> Result<()> {
    let flags = tx.flags().await.unwrap_or_default();
    let op_type = if flags.write_without_response {
        WriteOp::Command
    } else {
        WriteOp::Request
    };
    let req = CharacteristicWriteRequest {
        op_type,
        ..Default::default()
    };
    tx.write_ext(data, &req)
        .await
        .with_context(|| format!("写入 ATVV TX 特征失败 (op={op_type:?}, len={})", data.len()))
}

async fn find_atvv_characteristics(
    dev: &Device,
) -> Result<Option<(Characteristic, Characteristic, Characteristic, Option<Characteristic>)>> {
    // Wait for GATT services to resolve after connection / wake-from-sleep (bail fast on disconnect)
    for _ in 0..35 {
        if !dev.is_connected().await.unwrap_or(false) {
            return Ok(None);
        }
        if dev.is_services_resolved().await.unwrap_or(false) {
            break;
        }
        time::sleep(Duration::from_millis(150)).await;
    }

    let services = dev.services().await.context("枚举 GATT 服务失败")?;
    let mut tx = None;
    let mut rx = None;
    let mut ctl = None;
    let mut batt = None;

    for svc in services {
        let Ok(uuid) = svc.uuid().await else {
            continue;
        };
        if uuid == ATVV_SERVICE_UUID {
            if let Ok(chars) = svc.characteristics().await {
                for ch in chars {
                    let Ok(cu) = ch.uuid().await else {
                        continue;
                    };
                    if cu == ATVV_TX_CHAR_UUID {
                        tx = Some(ch);
                    } else if cu == ATVV_RX_CHAR_UUID {
                        rx = Some(ch);
                    } else if cu == ATVV_CTL_CHAR_UUID {
                        ctl = Some(ch);
                    }
                }
            }
        } else if uuid == BATTERY_SERVICE_UUID {
            if let Ok(chars) = svc.characteristics().await {
                for ch in chars {
                    if ch.uuid().await.ok() == Some(BATTERY_LEVEL_CHAR_UUID) {
                        batt = Some(ch);
                    }
                }
            }
        }
    }

    match (tx, rx, ctl) {
        (Some(t), Some(r), Some(c)) => Ok(Some((t, r, c, batt))),
        _ => Ok(None),
    }
}

async fn find_target_atvv_device_across_adapters(
    adapters: &[(String, Adapter)],
    configured_mac: &str,
) -> Result<Option<(String, Device)>> {
    // 1. Explicit MAC configured by user: check already-connected devices across ALL adapters first
    if !configured_mac.trim().is_empty() {
        let Ok(target_addr) = Address::from_str(configured_mac.trim()) else {
            return Ok(None);
        };

        let mut paired_candidates: Vec<(String, Device)> = Vec::new();
        for (adapter_name, adapter) in adapters {
            let Ok(addrs) = adapter.device_addresses().await else {
                continue;
            };
            if !addrs.contains(&target_addr) {
                continue;
            }
            if let Ok(dev) = adapter.device(target_addr) {
                if dev.is_connected().await.unwrap_or(false) {
                    return Ok(Some((adapter_name.clone(), dev)));
                }
                if dev.is_paired().await.unwrap_or(false) {
                    paired_candidates.push((adapter_name.clone(), dev));
                }
            }
        }

        // Gentle reconnect attempt on paired candidates if not yet connected
        for (adapter_name, dev) in paired_candidates {
            let _ = time::timeout(Duration::from_secs(4), dev.connect()).await;
            if dev.is_connected().await.unwrap_or(false) {
                return Ok(Some((adapter_name, dev)));
            }
        }
        return Ok(None);
    }

    // 2. Auto-detect any connected paired device exposing ATVV GATT service across ALL adapters
    for (adapter_name, adapter) in adapters {
        let Ok(addrs) = adapter.device_addresses().await else {
            continue;
        };
        for addr in addrs {
            let Ok(dev) = adapter.device(addr) else {
                continue;
            };
            if !dev.is_connected().await.unwrap_or(false) {
                continue;
            }
            if device_has_atvv_uuid(&dev).await {
                return Ok(Some((adapter_name.clone(), dev)));
            }
            let name = dev.name().await.ok().flatten().unwrap_or_default();
            if looks_like_remote_name(&name)
                && find_atvv_characteristics(&dev).await.ok().flatten().is_some()
            {
                return Ok(Some((adapter_name.clone(), dev)));
            }
        }
    }

    Ok(None)
}

async fn read_battery(dev: &Device, batt_char: Option<&Characteristic>) -> Option<u8> {
    if let Ok(Some(pct)) = dev.battery_percentage().await {
        return Some(pct);
    }
    if let Some(ch) = batt_char {
        if let Ok(bytes) = ch.read().await {
            if let Some(&val) = bytes.first() {
                return Some(val.min(100));
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    Disconnected,
    ReconnectNow,
}

async fn run_connected_session(
    state: Arc<AppState>,
    session: &Session,
    adapter_name: &str,
    dev: Device,
    cmd_rx: &mut mpsc::Receiver<AtvvCommand>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<SessionExit> {
    let addr_str = dev.address().to_string();
    let dev_name = match dev.name().await.ok().flatten() {
        Some(n) if !n.is_empty() => n,
        _ => dev.alias().await.unwrap_or_else(|_| addr_str.clone()),
    };

    let Some((tx_ch, rx_ch, ctl_ch, batt_ch)) = find_atvv_characteristics(&dev).await? else {
        bail!("设备 {dev_name} ({addr_str}) 未暴露 ATVV GATT 特征 (AB5E0001-...)");
    };

    let ctl_stream = ctl_ch.notify().await.context("订阅 ATVV CTL 通知失败")?;
    let rx_stream = rx_ch.notify().await.context("订阅 ATVV RX 音频通知失败")?;
    tokio::pin!(ctl_stream);
    tokio::pin!(rx_stream);

    // Capability negotiation: send GET_CAPS (v1.0) and wait up to 2s for CAPS_RESP
    write_atvv_tx(&tx_ch, &build_get_caps_cmd()).await?;
    let mut proto = match time::timeout(Duration::from_secs(2), async {
        while let Some(data) = ctl_stream.next().await {
            if let Some(caps) = parse_caps_resp(&data) {
                return Some(caps);
            }
        }
        None
    })
    .await
    {
        Ok(Some(caps)) => {
            info!(
                adapter = %adapter_name,
                device = %dev_name,
                version = %caps.version,
                model = %caps.interaction_model,
                frame_size = caps.audio_frame_size,
                "ATVV 能力协商成功"
            );
            AtvvProtocol::from_caps(caps)?
        }
        _ => {
            warn!(adapter = %adapter_name, device = %dev_name, "未收到 CAPS_RESP，回退到 ATVV v0.4 兼容模式");
            AtvvProtocol::fallback_v04()
        }
    };

    let batt = read_battery(&dev, batt_ch.as_ref()).await;
    {
        let mut r = state.remote.write().await;
        r.connected = true;
        r.streaming = false;
        r.state_label = "遥控器已就绪 (ATVV 待命)".into();
        r.name = Some(dev_name.clone());
        r.address = Some(addr_str.clone());
        r.battery_percent = batt;
        r.protocol_version = Some(proto.caps.version.to_string());
        r.codec = Some(proto.codec.label().into());
        r.interaction_model = Some(proto.caps.interaction_model.to_string());
        r.last_error = None;
    }
    state.notify_bt_connected(true);
    state.emit(LiveEvent::StatusChanged);

    let dev_events_opt = dev.events().await.ok();
    let mut dev_events = dev_events_opt.map(Box::pin);
    let sess_events_opt = session.events().await.ok();
    let mut sess_events = sess_events_opt.map(Box::pin);

    let mut post = AudioPostProcessor::default();
    let mut streaming = false;
    let mut current_stream_id: u8 = 0;
    let mut last_audio_start = Instant::now() - Duration::from_secs(10);
    let mut last_rx_frame = Instant::now();
    let mut next_keepalive_at = Instant::now() + KEEPALIVE_INTERVAL;
    let mut exit_reason = SessionExit::Disconnected;

    let mut conn_check = time::interval(FALLBACK_CONN_CHECK_INTERVAL);
    conn_check.tick().await;
    let mut batt_tick = time::interval(BATTERY_POLL_INTERVAL);
    batt_tick.tick().await;

    loop {
        // Only arm frame-idle & keepalive timers while actively streaming (zero wakeups when idle).
        let keepalive_fut = async {
            if streaming {
                let remain = next_keepalive_at.saturating_duration_since(Instant::now());
                time::sleep(remain).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let frame_timeout_fut = async {
            if streaming {
                let deadline = last_rx_frame + FRAME_IDLE_TIMEOUT;
                let remain = deadline.saturating_duration_since(Instant::now());
                time::sleep(remain).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let dev_event_fut = async {
            match dev_events.as_mut() {
                Some(s) => s.next().await,
                None => std::future::pending().await,
            }
        };
        let sess_event_fut = async {
            match sess_events.as_mut() {
                Some(s) => s.next().await,
                None => std::future::pending().await,
            }
        };

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    if streaming {
                        let _ = write_atvv_tx(&tx_ch, &proto.mic_close_cmd(current_stream_id)).await;
                        let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                    }
                    break;
                }
            }
            sess_ev_opt = sess_event_fut => {
                match sess_ev_opt {
                    Some(SessionEvent::AdapterRemoved(removed)) => {
                        if should_break_session_on_adapter_removed(adapter_name, &removed) {
                            info!(adapter = %removed, device = %dev_name, "BlueZ 蓝牙适配器已移除，结束当前 ATVV 会话并等待恢复");
                            break;
                        }
                    }
                    Some(SessionEvent::AdapterAdded(added)) => {
                        debug!(adapter = %added, "BlueZ 检测到新蓝牙适配器");
                    }
                    None => {
                        sess_events = None;
                    }
                }
            }
            ev_opt = dev_event_fut => {
                match ev_opt {
                    Some(bluer::DeviceEvent::PropertyChanged(prop)) => {
                        match prop {
                            bluer::DeviceProperty::Connected(false) => {
                                info!(adapter = %adapter_name, device = %dev_name, "BlueZ 事件通知：蓝牙遥控器已断开连接");
                                break;
                            }
                            bluer::DeviceProperty::BatteryPercentage(pct) => {
                                state.remote.write().await.battery_percent = Some(pct);
                                state.emit(LiveEvent::StatusChanged);
                            }
                            _ => {}
                        }
                    }
                    None => {
                        dev_events = None;
                        if !dev.is_connected().await.unwrap_or(false) {
                            info!(adapter = %adapter_name, device = %dev_name, "BlueZ 设备事件流结束且设备已断开");
                            break;
                        }
                    }
                }
            }
            _ = conn_check.tick() => {
                if !dev.is_connected().await.unwrap_or(false) {
                    info!(device = %dev_name, "蓝牙遥控器已断开连接");
                    break;
                }
            }
            _ = batt_tick.tick() => {
                if let Some(pct) = read_battery(&dev, batt_ch.as_ref()).await {
                    let prev = state.remote.read().await.battery_percent;
                    if prev != Some(pct) {
                        state.remote.write().await.battery_percent = Some(pct);
                        state.emit(LiveEvent::StatusChanged);
                    }
                }
            }
            _ = keepalive_fut => {
                let cmd = proto.keepalive_cmd(current_stream_id);
                if let Err(e) = write_atvv_tx(&tx_ch, &cmd).await {
                    warn!("发送 ATVV 保活指令失败: {e:#}");
                    break;
                }
                next_keepalive_at = Instant::now() + KEEPALIVE_INTERVAL;
                debug!("已发送 ATVV 保活指令");
            }
            _ = frame_timeout_fut => {
                warn!("ATVV 音频帧超时，自动结束本次语音流");
                let _ = write_atvv_tx(&tx_ch, &proto.mic_close_cmd(current_stream_id)).await;
                streaming = false;
                proto.reset_stream();
                post.reset();
                let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                {
                    let mut r = state.remote.write().await;
                    r.streaming = false;
                    r.state_label = "遥控器已就绪 (ATVV 待命)".into();
                }
                state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: false });
                state.emit(LiveEvent::StatusChanged);
                let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStopped);
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    AtvvCommand::OpenMic => {
                        if !streaming {
                            info!("收到外部 OpenMic 请求，发送 ATVV MIC_OPEN");
                            let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                            if let Err(e) = write_atvv_tx(&tx_ch, &proto.mic_open_cmd()).await {
                                warn!("发送 MIC_OPEN 失败: {e:#}");
                            }
                        }
                    }
                    AtvvCommand::CloseMic => {
                        if streaming {
                            info!("收到外部 CloseMic 请求，发送 ATVV MIC_CLOSE");
                            let _ = write_atvv_tx(&tx_ch, &proto.mic_close_cmd(current_stream_id)).await;
                            streaming = false;
                            proto.reset_stream();
                            post.reset();
                            let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                            {
                                let mut r = state.remote.write().await;
                                r.streaming = false;
                                r.state_label = "遥控器已就绪 (ATVV 待命)".into();
                            }
                            state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: false });
                            state.emit(LiveEvent::StatusChanged);
                        }
                    }
                    AtvvCommand::Reconnect => {
                        info!("收到重连指令，重新初始化 ATVV 会话");
                        exit_reason = SessionExit::ReconnectNow;
                        break;
                    }
                    AtvvCommand::WakeProbe => {
                        debug!("ATVV 会话已在线，忽略 WakeProbe");
                    }
                }
            }
            ctl_opt = ctl_stream.next() => {
                let Some(data) = ctl_opt else {
                    info!("ATVV CTL 通知流已关闭");
                    break;
                };
                match proto.parse_ctl(&data) {
                    CtlEvent::StartSearch => {
                        if streaming {
                            // G9N9N HoldToTalk sends a duplicate START_SEARCH right after AUDIO_START!
                            if proto.should_ignore_start_search_while_streaming()
                                || last_audio_start.elapsed() < Duration::from_millis(500)
                            {
                                debug!("忽略重复的 START_SEARCH (HoldToTalk 防抖)");
                            } else {
                                info!("收到 START_SEARCH (切换关闭麦克风)");
                                let _ = write_atvv_tx(&tx_ch, &proto.mic_close_cmd(current_stream_id)).await;
                                streaming = false;
                                proto.reset_stream();
                                post.reset();
                                let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                                {
                                    let mut r = state.remote.write().await;
                                    r.streaming = false;
                                    r.state_label = "遥控器已就绪 (ATVV 待命)".into();
                                }
                                state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: false });
                                state.emit(LiveEvent::StatusChanged);
                                let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStopped);
                            }
                        } else {
                            info!("收到遥控器 START_SEARCH，预热音频管线并发送 MIC_OPEN");
                            let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                            if let Err(e) = write_atvv_tx(&tx_ch, &proto.mic_open_cmd()).await {
                                warn!("响应 START_SEARCH 发送 MIC_OPEN 失败: {e:#}");
                            }
                        }
                    }
                    CtlEvent::AudioStart { reason, codec, stream_id } => {
                        info!(?reason, ?codec, stream_id, "ATVV AUDIO_START: 开始接收遥控器语音流");
                        proto.codec = codec;
                        proto.reset_stream();
                        post.reset();
                        current_stream_id = stream_id;
                        streaming = true;
                        last_audio_start = Instant::now();
                        last_rx_frame = Instant::now();
                        next_keepalive_at = Instant::now() + KEEPALIVE_INTERVAL;
                        let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                        {
                            let mut r = state.remote.write().await;
                            r.streaming = true;
                            r.codec = Some(codec.label().into());
                            r.state_label = "正在接收语音流...".into();
                        }
                        state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: true });
                        state.emit(LiveEvent::StatusChanged);
                        let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStarted);
                    }
                    CtlEvent::AudioStop { reason } => {
                        info!(?reason, "ATVV AUDIO_STOP: 遥控器语音流结束");
                        if streaming && !matches!(reason, AudioStopReason::HttButtonRelease) {
                            let _ = write_atvv_tx(&tx_ch, &proto.mic_close_cmd(current_stream_id)).await;
                        }
                        let was_streaming = streaming;
                        streaming = false;
                        proto.reset_stream();
                        post.reset();
                        let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                        {
                            let mut r = state.remote.write().await;
                            r.streaming = false;
                            r.state_label = "遥控器已就绪 (ATVV 待命)".into();
                        }
                        state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: false });
                        state.emit(LiveEvent::StatusChanged);
                        if was_streaming {
                            let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStopped);
                        }
                    }
                    CtlEvent::AudioSync(sync) => {
                        debug!(?sync, "ATVV AUDIO_SYNC");
                        proto.on_audio_sync(&sync);
                    }
                    CtlEvent::MicOpenError(code) => {
                        warn!(code, "ATVV MIC_OPEN_ERROR");
                        streaming = false;
                        let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
                        state.remote.write().await.last_error = Some(format!("ATVV MIC_OPEN_ERROR (0x{code:04x})"));
                        state.emit(LiveEvent::StatusChanged);
                    }
                    CtlEvent::CapsResp(_) | CtlEvent::Unknown(_) => {
                        debug!(?data, "忽略其他 ATVV CTL 包");
                    }
                }
            }
            rx_opt = rx_stream.next() => {
                let Some(chunk) = rx_opt else {
                    info!("ATVV RX 音频流已关闭");
                    break;
                };
                last_rx_frame = Instant::now();
                if !streaming {
                    streaming = true;
                    last_audio_start = Instant::now();
                    next_keepalive_at = Instant::now() + KEEPALIVE_INTERVAL;
                    let _ = state.audio_cmd_tx.try_send(AudioCommand::PrepareStream);
                    {
                        let mut r = state.remote.write().await;
                        r.streaming = true;
                        r.state_label = "正在接收语音流...".into();
                    }
                    state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: true });
                    state.emit(LiveEvent::StatusChanged);
                    let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStarted);
                }

                let frames = proto.decode_rx_chunk(&chunk);
                if frames.is_empty() {
                    continue;
                }
                let (gain, filter) = {
                    let cfg = state.config.read().await;
                    (cfg.voice.audio_gain, cfg.voice.audio_filter)
                };
                for frame in frames {
                    let pcm_16k = post.process_to_16k(
                        &frame.samples,
                        frame.codec.sample_rate(),
                        gain,
                        filter,
                    );
                    let _ = state.pcm_tx.try_send(pcm_16k);
                }
            }
        }
    }

    if streaming {
        let _ = state.audio_cmd_tx.try_send(AudioCommand::EndStream);
        state.emit(LiveEvent::ButtonActivity { button_id: "voice".into(), pressed: false });
        let _ = state.voice_tx.try_send(VoiceTriggerSignal::RemoteAtvvStopped);
    }
    state.notify_bt_connected(false);
    Ok(exit_reason)
}

/// Top-level resilient ATVV loop: dynamically discovers all active BlueZ adapters on every
/// probe (surviving `hci0` -> `hci1` firmware resets/re-enumeration) and auto-reconnects forever.
pub async fn run_atvv_manager(
    state: Arc<AppState>,
    mut cmd_rx: mpsc::Receiver<AtvvCommand>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut cached_session: Option<Session> = None;
    let mut session_events = None;
    let mut consecutive_failures: u32 = 0;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if cached_session.is_none() {
            match Session::new().await {
                Ok(session) => {
                    session_events = session.events().await.ok().map(Box::pin);
                    cached_session = Some(session);
                }
                Err(e) => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    {
                        let mut r = state.remote.write().await;
                        r.connected = false;
                        r.streaming = false;
                        r.state_label = "等待 BlueZ 服务就绪".into();
                        r.last_error = Some(format!("BlueZ D-Bus 不可用: {e}"));
                    }
                    state.emit(LiveEvent::StatusChanged);
                    tokio::select! {
                        _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
                        _ = time::sleep(Duration::from_secs(5)) => {}
                    }
                    continue;
                }
            }
        }

        let adapters_res = {
            let session = cached_session.as_ref().unwrap();
            all_active_adapters(session).await
        };

        let adapters = match adapters_res {
            Ok(list) if !list.is_empty() => list,
            Ok(_) => {
                {
                    let mut r = state.remote.write().await;
                    let changed = r.connected || r.state_label != "未检测到蓝牙适配器";
                    r.connected = false;
                    r.streaming = false;
                    r.state_label = "未检测到蓝牙适配器".into();
                    r.last_error = Some("BlueZ 当前没有可用的蓝牙适配器".into());
                    if changed {
                        drop(r);
                        state.emit(LiveEvent::StatusChanged);
                    }
                }
                let sess_ev_fut = async {
                    match session_events.as_mut() {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
                    ev = sess_ev_fut => {
                        match ev {
                            Some(SessionEvent::AdapterAdded(name)) => {
                                info!(adapter = %name, "BlueZ 检测到蓝牙适配器恢复，立即探测遥控器");
                                time::sleep(Duration::from_millis(300)).await;
                            }
                            Some(SessionEvent::AdapterRemoved(_)) => {}
                            None => {
                                session_events = None;
                                cached_session = None;
                            }
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        if matches!(cmd, Some(AtvvCommand::Reconnect)) {
                            cached_session = None;
                            session_events = None;
                        }
                    }
                    _ = time::sleep(Duration::from_secs(5)) => {}
                }
                continue;
            }
            Err(e) => {
                warn!("枚举 BlueZ 蓝牙适配器失败，将重置 D-Bus 会话: {e:#}");
                cached_session = None;
                session_events = None;
                consecutive_failures = consecutive_failures.saturating_add(1);
                tokio::select! {
                    _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
                    _ = time::sleep(next_retry_delay(consecutive_failures)) => {}
                }
                continue;
            }
        };

        let configured_mac = state.config.read().await.device.bluetooth_mac.clone();
        let find_res = find_target_atvv_device_across_adapters(&adapters, &configured_mac).await;

        let mut reset_session_now = false;
        match find_res {
            Ok(Some((adapter_name, dev))) => {
                let session_ref = cached_session.as_ref().unwrap();
                match run_connected_session(
                    state.clone(),
                    session_ref,
                    &adapter_name,
                    dev,
                    &mut cmd_rx,
                    &mut shutdown_rx,
                )
                .await
                {
                    Ok(SessionExit::ReconnectNow) => {
                        consecutive_failures = 0;
                        reset_session_now = true;
                    }
                    Ok(SessionExit::Disconnected) => {
                        consecutive_failures = 0;
                    }
                    Err(e) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        warn!(adapter = %adapter_name, attempt = consecutive_failures, "ATVV 会话结束: {e:#}");
                        state.remote.write().await.last_error = Some(e.to_string());
                    }
                }
                {
                    let mut r = state.remote.write().await;
                    r.connected = false;
                    r.streaming = false;
                    r.state_label = disconnected_state_label(r.evdev_path.is_some()).into();
                    r.battery_percent = None;
                }
                state.notify_bt_connected(false);
                state.emit(LiveEvent::StatusChanged);
            }
            Ok(None) => {
                consecutive_failures = 0;
                // Drain queued non-reconnect commands while offline
                while let Ok(cmd) = cmd_rx.try_recv() {
                    if matches!(cmd, AtvvCommand::Reconnect) {
                        reset_session_now = true;
                    }
                }
                let mut should_emit = false;
                {
                    let mut r = state.remote.write().await;
                    let expected_label = disconnected_state_label(r.evdev_path.is_some());
                    if r.connected || r.state_label != expected_label {
                        r.connected = false;
                        r.streaming = false;
                        r.state_label = expected_label.into();
                        r.last_error = None;
                        should_emit = true;
                    }
                }
                if should_emit {
                    state.emit(LiveEvent::StatusChanged);
                }
            }
            Err(e) => {
                debug!("扫描已连接 ATVV 设备时出错，将重置 BlueZ 会话: {e:#}");
                cached_session = None;
                session_events = None;
                consecutive_failures = consecutive_failures.saturating_add(1);
            }
        }

        if reset_session_now {
            cached_session = None;
            session_events = None;
            continue;
        }

        // Wait cleanly for adapter hotplug, evdev wake-probe, explicit reconnect, or bounded retry
        let wait_dur = next_retry_delay(consecutive_failures);
        let sess_ev_fut = async {
            match session_events.as_mut() {
                Some(s) => s.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            ev = sess_ev_fut => {
                match ev {
                    Some(SessionEvent::AdapterAdded(name)) => {
                        info!(adapter = %name, "BlueZ 检测到新蓝牙适配器，立即重新探测遥控器");
                        time::sleep(Duration::from_millis(300)).await;
                    }
                    Some(SessionEvent::AdapterRemoved(name)) => {
                        info!(adapter = %name, "BlueZ 蓝牙适配器已移除");
                    }
                    None => {
                        session_events = None;
                        cached_session = None;
                    }
                }
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(AtvvCommand::Reconnect) => {
                        info!("收到重连指令，重置 BlueZ 会话并立即重新探测蓝牙遥控器");
                        cached_session = None;
                        session_events = None;
                    }
                    Some(AtvvCommand::WakeProbe) => {
                        debug!("收到 evdev 唤醒探测信号，立即重新探测 ATVV 蓝牙遥控器");
                    }
                    _ => {}
                }
            }
            _ = time::sleep(wait_dur) => {}
        }
    }
    info!("ATVV 蓝牙语音引擎已退出");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_bt_dev(addr: &str, connected: bool, paired: bool, is_atvv: bool, rssi: Option<i16>) -> BluetoothDeviceInfo {
        BluetoothDeviceInfo {
            address: addr.into(),
            name: "Chromecast Remote".into(),
            alias: "Chromecast Remote".into(),
            paired,
            trusted: paired,
            connected,
            rssi,
            battery: None,
            is_atvv,
            is_likely_remote: is_atvv,
        }
    }

    #[test]
    fn test_select_preferred_adapter_names_handles_hci_reenumeration() {
        let names = vec![
            "hci1".to_string(),
            "".to_string(),
            "hci1".to_string(),
            "hci0".to_string(),
        ];
        assert_eq!(select_preferred_adapter_names(&names), vec!["hci0", "hci1"]);

        // After MT7961 coredump recovery, only hci1 remains
        let post_reset = vec!["hci1".to_string()];
        assert_eq!(select_preferred_adapter_names(&post_reset), vec!["hci1"]);
    }

    #[test]
    fn test_dedup_bluetooth_devices_prefers_connected_entry_across_adapters() {
        let stale_hci0 = mk_bt_dev("AA:BB:CC:DD:EE:FF", false, true, true, None);
        let live_hci1 = mk_bt_dev("aa:bb:cc:dd:ee:ff", true, true, true, Some(-52));
        let other = mk_bt_dev("11:22:33:44:55:66", false, true, false, Some(-40));

        let deduped = dedup_bluetooth_devices(vec![other, stale_hci0, live_hci1]);
        assert_eq!(deduped.len(), 2);
        assert!(deduped[0].connected);
        assert!(deduped[0].is_atvv);
        assert_eq!(deduped[0].rssi, Some(-52));
    }

    #[test]
    fn test_retry_backoff_and_adapter_removal_predicate() {
        assert_eq!(next_retry_delay(0), Duration::from_secs(5));
        assert_eq!(next_retry_delay(1), Duration::from_secs(1));
        assert_eq!(next_retry_delay(2), Duration::from_secs(2));
        assert_eq!(next_retry_delay(3), Duration::from_secs(4));
        assert_eq!(next_retry_delay(4), Duration::from_secs(5));
        assert_eq!(next_retry_delay(99), Duration::from_secs(5));

        assert!(should_break_session_on_adapter_removed("hci0", "hci0"));
        assert!(!should_break_session_on_adapter_removed("hci1", "hci0"));
        assert!(!should_break_session_on_adapter_removed("", "hci0"));
    }

    #[test]
    fn test_disconnected_state_label_distinguishes_hid_vs_offline() {
        assert_eq!(disconnected_state_label(true), "按键已连 · 等待 ATVV 语音通道重连");
        assert_eq!(disconnected_state_label(false), "等待蓝牙遥控器连接");
    }
}
