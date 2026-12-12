use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, watch, RwLock};

use crate::config::{AppConfig, VoiceMode};
use crate::status_cache::{probe_permissions_live, StatusCache};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RemoteStatus {
    pub connected: bool,
    pub streaming: bool,
    pub state_label: String,
    pub name: Option<String>,
    pub address: Option<String>,
    pub battery_percent: Option<u8>,
    pub protocol_version: Option<String>,
    pub codec: Option<String>,
    pub interaction_model: Option<String>,
    pub evdev_path: Option<String>,
    pub evdev_name: Option<String>,
    pub evdev_grabbed: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioStatus {
    pub virtual_mic_ready: bool,
    pub source_name: String,
    pub source_description: String,
    pub streaming_pcm: bool,
    pub rms: f32,
    pub peak: f32,
    pub frames_decoded: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NiriStatus {
    pub connected: bool,
    pub window_id: Option<u64>,
    pub app_id: String,
    pub title: String,
    pub active_profile_id: String,
    pub active_profile_name: String,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WetypexStatus {
    pub installed: bool,
    pub fcitx5_active_im: String,
    pub voice_daemon_ok: bool,
    pub voice_state: String,
    pub voice_provider: String,
    pub voice_microphone: String,
    pub bound_to_voxmote: bool,
    pub backup_exists: bool,
    pub effective_hold_shortcut: String,
    pub effective_toggle_shortcut: String,
    pub voice_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PermissionCheck {
    pub uinput_rw: bool,
    pub in_input_group: bool,
    pub input_devices_readable: bool,
    pub pipewire_ok: bool,
    pub bluez_ok: bool,
    pub niri_ok: bool,
    pub wetypex_ok: bool,
    pub bluetoothctl_installed: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedKeyEvent {
    pub timestamp_ms: u64,
    pub device_path: String,
    pub device_name: String,
    pub code: u16,
    pub key_name: String,
    pub mapped_button: Option<String>,
    pub value: i32, // 0=up, 1=down, 2=repeat
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionLogEntry {
    pub timestamp_ms: u64,
    pub source: String,
    pub button_id: String,
    pub trigger: String,
    pub profile_id: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BluetoothDeviceInfo {
    pub address: String,
    pub name: String,
    pub alias: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    pub rssi: Option<i16>,
    pub battery: Option<u8>,
    pub is_atvv: bool,
    pub is_likely_remote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum LiveEvent {
    StatusChanged,
    AudioLevel { rms: f32, peak: f32, streaming: bool },
    NiriChanged(NiriStatus),
    ButtonActivity { button_id: String, pressed: bool },
    KeyCaptured(CapturedKeyEvent),
    ActionExecuted(ActionLogEntry),
    BluetoothUpdated,
}

/// Commands sent from voice/input layer to ATVV manager.
#[derive(Debug, Clone)]
pub enum AtvvCommand {
    OpenMic,
    CloseMic,
    Reconnect,
    /// Wake up idle ATVV discovery immediately without disrupting an already-connected session.
    WakeProbe,
}

/// Control hints sent to the audio feeder pipeline for zero-clipping pre-roll & warm start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCommand {
    /// Pre-warm `pw-play` and arm the pre-roll onset buffer before the first PCM frame arrives.
    PrepareStream,
    /// Flush any remaining pre-roll audio cleanly when speech stops.
    EndStream,
}

/// Signals sent from ATVV manager or input engine when voice streaming starts/stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceTriggerSignal {
    RemoteAtvvStarted,
    RemoteAtvvStopped,
    ButtonVoicePressed { mode: Option<VoiceMode> },
    ButtonVoiceReleased { mode: Option<VoiceMode> },
    ButtonVoiceTapped { mode: Option<VoiceMode> },
}

pub struct AppState {
    pub config_path: PathBuf,
    pub config: RwLock<AppConfig>,
    pub remote: RwLock<RemoteStatus>,
    pub audio: RwLock<AudioStatus>,
    pub niri: RwLock<NiriStatus>,
    pub status_cache: StatusCache,
    pub capture_mode: RwLock<bool>,
    pub bluetooth_scanning: RwLock<bool>,
    pub voice_session_active: RwLock<bool>,
    pub recent_actions: RwLock<VecDeque<ActionLogEntry>>,
    pub recent_captures: RwLock<VecDeque<CapturedKeyEvent>>,
    pub events_tx: broadcast::Sender<LiveEvent>,
    pub atvv_cmd_tx: mpsc::Sender<AtvvCommand>,
    pub audio_cmd_tx: mpsc::Sender<AudioCommand>,
    pub voice_tx: mpsc::Sender<VoiceTriggerSignal>,
    pub pcm_tx: mpsc::Sender<Vec<i16>>,
    pub config_rev_tx: watch::Sender<u64>,
    pub bt_connected_tx: watch::Sender<bool>,
}

impl AppState {
    pub fn new(
        config_path: PathBuf,
        config: AppConfig,
        atvv_cmd_tx: mpsc::Sender<AtvvCommand>,
        audio_cmd_tx: mpsc::Sender<AudioCommand>,
        voice_tx: mpsc::Sender<VoiceTriggerSignal>,
        pcm_tx: mpsc::Sender<Vec<i16>>,
    ) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(256);
        let (config_rev_tx, _) = watch::channel(0u64);
        let (bt_connected_tx, _) = watch::channel(false);
        let default_profile = config
            .resolve_profile("")
            .map(|p| (p.id.clone(), p.name.clone()))
            .unwrap_or_else(|| ("default".into(), "全局默认".into()));

        Arc::new(Self {
            config_path,
            config: RwLock::new(config),
            remote: RwLock::new(RemoteStatus {
                state_label: "等待蓝牙遥控器连接".into(),
                ..Default::default()
            }),
            audio: RwLock::new(AudioStatus {
                source_name: crate::audio::VIRTUAL_SOURCE_NAME.into(),
                source_description: crate::audio::VIRTUAL_SOURCE_DESC.into(),
                ..Default::default()
            }),
            niri: RwLock::new(NiriStatus {
                active_profile_id: default_profile.0,
                active_profile_name: default_profile.1,
                ..Default::default()
            }),
            status_cache: StatusCache::new(),
            capture_mode: RwLock::new(false),
            bluetooth_scanning: RwLock::new(false),
            voice_session_active: RwLock::new(false),
            recent_actions: RwLock::new(VecDeque::with_capacity(40)),
            recent_captures: RwLock::new(VecDeque::with_capacity(40)),
            events_tx,
            atvv_cmd_tx,
            audio_cmd_tx,
            voice_tx,
            pcm_tx,
            config_rev_tx,
            bt_connected_tx,
        })
    }

    pub fn emit(&self, ev: LiveEvent) {
        let _ = self.events_tx.send(ev);
    }

    pub fn bump_config_rev(&self) {
        let next = self.config_rev_tx.borrow().wrapping_add(1);
        let _ = self.config_rev_tx.send(next);
    }

    pub fn notify_bt_connected(&self, connected: bool) {
        if *self.bt_connected_tx.borrow() != connected {
            let _ = self.bt_connected_tx.send(connected);
        }
    }

    pub async fn push_action_log(&self, entry: ActionLogEntry) {
        {
            let mut logs = self.recent_actions.write().await;
            if logs.len() >= 30 {
                logs.pop_back();
            }
            logs.push_front(entry.clone());
        }
        self.emit(LiveEvent::ActionExecuted(entry));
    }

    pub async fn push_capture_event(&self, ev: CapturedKeyEvent) {
        {
            let mut logs = self.recent_captures.write().await;
            if logs.len() >= 30 {
                logs.pop_back();
            }
            logs.push_front(ev.clone());
        }
        self.emit(LiveEvent::KeyCaptured(ev));
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Live permission self-check entry point used by CLI `--check`.
pub async fn check_permissions() -> PermissionCheck {
    probe_permissions_live().await
}
