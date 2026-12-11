pub mod adpcm;
pub mod protocol;

use anyhow::{bail, Context, Result};
use bluer::gatt::remote::{Characteristic, CharacteristicWriteRequest};
use bluer::gatt::WriteOp;
use bluer::{Adapter, Address, Device};
use futures::StreamExt;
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

/// List all known BlueZ devices (paired or recently discovered) via BlueZ D-Bus.
pub async fn list_bluetooth_devices() -> Result<Vec<BluetoothDeviceInfo>> {
    let session = bluer::Session::new()
        .await
        .context("无法连接 BlueZ D-Bus (请确认 bluetooth.service 正在运行)")?;
    let adapter = session
        .default_adapter()
        .await
        .context("未找到可用的蓝牙适配器")?;
    let addrs = adapter.device_addresses().await?;

    let mut list = Vec::new();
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
        let is_likely_remote = is_atvv || looks_like_remote_name(&name) || looks_like_remote_name(&alias);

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

    // Sort: ATVV/remotes first, then connected, then paired, then strongest RSSI
    list.sort_by(|a, b| {
        b.is_atvv
            .cmp(&a.is_atvv)
            .then(b.is_likely_remote.cmp(&a.is_likely_remote))
            .then(b.connected.cmp(&a.connected))
            .then(b.paired.cmp(&a.paired))
            .then(b.rssi.unwrap_or(-120).cmp(&a.rssi.unwrap_or(-120)))
    });

    Ok(list)
}

/// Start a timed BLE discovery scan via BlueZ D-Bus (auto-stops after `duration_secs`).
pub async fn start_bluetooth_scan(state: Arc<AppState>, duration_secs: u64) -> Result<()> {
    {
        let scanning = *state.bluetooth_scanning.read().await;
        if scanning {
            return Ok(());
        }
    }
    let session = bluer::Session::new()
        .await
        .context("无法连接 BlueZ D-Bus")?;
    let adapter = session
        .default_adapter()
        .await
        .context("未找到可用蓝牙适配器")?;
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
    let session = bluer::Session::new()
        .await
        .context("无法连接 BlueZ D-Bus")?;
    let adapter = session
        .default_adapter()
        .await
        .context("未找到可用蓝牙适配器")?;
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
    // Wait briefly for GATT services to resolve after connection
    for _ in 0..20 {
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

async fn find_target_atvv_device(adapter: &Adapter, configured_mac: &str) -> Result<Option<Device>> {
    let addrs = adapter.device_addresses().await?;

    // 1. Explicit MAC configured by user
    if !configured_mac.trim().is_empty() {
        if let Ok(target_addr) = Address::from_str(configured_mac.trim()) {
            if let Ok(dev) = adapter.device(target_addr) {
                if dev.is_connected().await.unwrap_or(false) {
                    return Ok(Some(dev));
                }
                // Try gentle reconnect if paired & trusted
                if dev.is_paired().await.unwrap_or(false) {
                    let _ = time::timeout(Duration::from_secs(4), dev.connect()).await;
                    if dev.is_connected().await.unwrap_or(false) {
                        return Ok(Some(dev));
                    }
                }
            }
        }
        return Ok(None);
    }

    // 2. Auto-detect any connected paired device exposing ATVV GATT service
    for addr in &addrs {
        let Ok(dev) = adapter.device(*addr) else {
            continue;
        };
        if !dev.is_connected().await.unwrap_or(false) {
            continue;
        }
        if device_has_atvv_uuid(&dev).await {
            return Ok(Some(dev));
        }
        let name = dev.name().await.ok().flatten().unwrap_or_default();
        if looks_like_remote_name(&name) && find_atvv_characteristics(&dev).await.ok().flatten().is_some() {
            return Ok(Some(dev));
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

async fn run_connected_session(
    state: Arc<AppState>,
    dev: Device,
    cmd_rx: &mut mpsc::Receiver<AtvvCommand>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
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
                device = %dev_name,
                version = %caps.version,
                model = %caps.interaction_model,
                frame_size = caps.audio_frame_size,
                "ATVV 能力协商成功"
            );
            AtvvProtocol::from_caps(caps)?
        }
        _ => {
            warn!(device = %dev_name, "未收到 CAPS_RESP，回退到 ATVV v0.4 兼容模式");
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

    let mut post = AudioPostProcessor::default();
    let mut streaming = false;
    let mut current_stream_id: u8 = 0;
    let mut last_audio_start = Instant::now() - Duration::from_secs(10);
    let mut last_rx_frame = Instant::now();
    let mut next_keepalive_at = Instant::now() + KEEPALIVE_INTERVAL;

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
            ev_opt = dev_event_fut => {
                match ev_opt {
                    Some(bluer::DeviceEvent::PropertyChanged(prop)) => {
                        match prop {
                            bluer::DeviceProperty::Connected(false) => {
                                info!(device = %dev_name, "BlueZ 事件通知：蓝牙遥控器已断开连接");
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
                        break;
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
    Ok(())
}

/// Top-level resilient ATVV loop: reuses a single BlueZ D-Bus session and auto-reconnects forever.
pub async fn run_atvv_manager(
    state: Arc<AppState>,
    mut cmd_rx: mpsc::Receiver<AtvvCommand>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut cached_session: Option<(bluer::Session, Adapter)> = None;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if cached_session.is_none() {
            match bluer::Session::new().await {
                Ok(session) => match session.default_adapter().await {
                    Ok(adapter) => {
                        cached_session = Some((session, adapter));
                    }
                    Err(e) => {
                        {
                            let mut r = state.remote.write().await;
                            r.connected = false;
                            r.streaming = false;
                            r.state_label = "未检测到蓝牙适配器".into();
                            r.last_error = Some(e.to_string());
                        }
                        state.emit(LiveEvent::StatusChanged);
                        tokio::select! {
                            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
                            _ = time::sleep(Duration::from_secs(6)) => {}
                        }
                        continue;
                    }
                },
                Err(e) => {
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
                        _ = time::sleep(Duration::from_secs(6)) => {}
                    }
                    continue;
                }
            }
        }

        let configured_mac = state.config.read().await.device.bluetooth_mac.clone();
        let find_res = {
            let (_, ref adapter) = cached_session.as_ref().unwrap();
            find_target_atvv_device(adapter, &configured_mac).await
        };

        match find_res {
            Ok(Some(dev)) => {
                if let Err(e) =
                    run_connected_session(state.clone(), dev, &mut cmd_rx, &mut shutdown_rx).await
                {
                    warn!("ATVV 会话结束: {e:#}");
                    state.remote.write().await.last_error = Some(e.to_string());
                }
                {
                    let mut r = state.remote.write().await;
                    r.connected = false;
                    r.streaming = false;
                    r.state_label = "等待蓝牙遥控器连接".into();
                    r.battery_percent = None;
                }
                state.notify_bt_connected(false);
                state.emit(LiveEvent::StatusChanged);
            }
            Ok(None) => {
                while cmd_rx.try_recv().is_ok() {}
                {
                    let mut r = state.remote.write().await;
                    if r.connected || r.state_label.is_empty() {
                        r.connected = false;
                        r.streaming = false;
                        r.state_label = "等待蓝牙遥控器连接".into();
                        r.last_error = None;
                    }
                }
            }
            Err(e) => {
                debug!("扫描已连接 ATVV 设备时出错，将重置 BlueZ 会话: {e:#}");
                cached_session = None;
            }
        }

        // Wait cleanly for reconnect command or relaxed 5s retry
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            cmd = cmd_rx.recv() => {
                if matches!(cmd, Some(AtvvCommand::Reconnect)) {
                    debug!("收到重连信号，立即重新探测蓝牙遥控器");
                }
            }
            _ = time::sleep(Duration::from_secs(5)) => {}
        }
    }
    info!("ATVV 蓝牙语音引擎已退出");
}
