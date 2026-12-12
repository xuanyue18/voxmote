//! Zero-fork in-memory TTL status cache for system permissions and `fcitx5-wetypex` probes.
//!
//! Guarantees that high-frequency endpoints (`GET /api/status`, SSE updates) read strictly
//! from memory without spawning external subprocesses (`fcitx5-wetypex-voice`, `pactl`, `niri`, etc.).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use crate::audio::VIRTUAL_SOURCE_NAME;
use crate::config::VoiceConfig;
use crate::state::{PermissionCheck, WetypexStatus};
use crate::wetypex::{
    probe_wetypex_live, WetypexProbe, DEFAULT_HOLD_SHORTCUT, DEFAULT_TOGGLE_SHORTCUT,
};

pub const PERMISSIONS_TTL: Duration = Duration::from_secs(60);
pub const WETYPEX_TTL: Duration = Duration::from_secs(15);

/// Generic in-memory cached value guarded by a time-to-live.
#[derive(Debug, Clone)]
pub struct TtlCache<T> {
    value: T,
    updated_at: Option<Instant>,
    ttl: Duration,
}

impl<T: Clone> TtlCache<T> {
    pub fn new(initial: T, ttl: Duration) -> Self {
        Self {
            value: initial,
            updated_at: None,
            ttl,
        }
    }

    pub fn snapshot(&self) -> T {
        self.value.clone()
    }

    pub fn is_stale(&self) -> bool {
        match self.updated_at {
            None => true,
            Some(ts) => ts.elapsed() >= self.ttl,
        }
    }

    pub fn update(&mut self, value: T) {
        self.value = value;
        self.updated_at = Some(Instant::now());
    }

    pub fn invalidate(&mut self) {
        self.updated_at = None;
    }

    #[cfg(test)]
    pub fn is_initialized(&self) -> bool {
        self.updated_at.is_some()
    }
}

/// Shared non-blocking status cache embedded in `AppState`.
pub struct StatusCache {
    permissions: RwLock<TtlCache<PermissionCheck>>,
    wetypex: RwLock<TtlCache<WetypexProbe>>,
    perm_refreshing: AtomicBool,
    wetypex_refreshing: AtomicBool,
}

impl StatusCache {
    pub fn new() -> Self {
        Self {
            permissions: RwLock::new(TtlCache::new(PermissionCheck::default(), PERMISSIONS_TTL)),
            wetypex: RwLock::new(TtlCache::new(WetypexProbe::default(), WETYPEX_TTL)),
            perm_refreshing: AtomicBool::new(false),
            wetypex_refreshing: AtomicBool::new(false),
        }
    }

    /// Pure memory read of cached permissions, overlaid with live daemon flags (zero subprocess forks).
    pub async fn permissions_snapshot(
        &self,
        pipewire_live: Option<bool>,
        niri_live: Option<bool>,
        uinput_live: Option<bool>,
    ) -> PermissionCheck {
        let mut perms = self.permissions.read().await.snapshot();
        if let Some(true) = pipewire_live {
            perms.pipewire_ok = true;
        }
        if let Some(true) = niri_live {
            perms.niri_ok = true;
        }
        if let Some(ready) = uinput_live {
            if ready {
                perms.uinput_rw = true;
            }
        }
        perms
    }

    /// Pure memory read of cached WeTypeX status, overlaid with live voice config & session flag (zero forks).
    pub async fn wetypex_snapshot(
        &self,
        voice_cfg: &VoiceConfig,
        voice_active: bool,
    ) -> WetypexStatus {
        let probe = self.wetypex.read().await.snapshot();
        build_wetypex_status(&probe, voice_cfg, voice_active)
    }

    /// Refresh permissions cache if stale or `force == true`. Uses single-flight to avoid thundering herds.
    pub async fn refresh_permissions(&self, force: bool) -> PermissionCheck {
        if !force && !self.permissions.read().await.is_stale() {
            return self.permissions.read().await.snapshot();
        }
        if self
            .perm_refreshing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return self.permissions.read().await.snapshot();
        }
        let fresh = probe_permissions_live().await;
        self.permissions.write().await.update(fresh.clone());
        self.perm_refreshing.store(false, Ordering::Release);
        fresh
    }

    /// Refresh WeTypeX cache if stale or `force == true`. Uses single-flight protection.
    pub async fn refresh_wetypex(&self, force: bool) -> WetypexProbe {
        if !force && !self.wetypex.read().await.is_stale() {
            return self.wetypex.read().await.snapshot();
        }
        if self
            .wetypex_refreshing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return self.wetypex.read().await.snapshot();
        }
        let fresh = probe_wetypex_live().await;
        self.wetypex.write().await.update(fresh.clone());
        self.wetypex_refreshing.store(false, Ordering::Release);
        fresh
    }

    /// Invalidate cached WeTypeX probe and immediately re-probe (used after bind/restore/config change).
    pub async fn invalidate_and_refresh_wetypex(&self) -> WetypexProbe {
        self.wetypex.write().await.invalidate();
        self.refresh_wetypex(true).await
    }

    /// Warm up both caches once on daemon startup.
    pub async fn warm_up(&self) {
        let (_, _) = tokio::join!(self.refresh_permissions(true), self.refresh_wetypex(true));
    }
}

pub fn build_wetypex_status(
    probe: &WetypexProbe,
    voice_cfg: &VoiceConfig,
    voice_active: bool,
) -> WetypexStatus {
    let effective_hold_shortcut = if !voice_cfg.hold_shortcut.trim().is_empty() {
        voice_cfg.hold_shortcut.trim().to_string()
    } else if !probe.hold_from_wetypex.is_empty() {
        probe.hold_from_wetypex.clone()
    } else {
        DEFAULT_HOLD_SHORTCUT.to_string()
    };

    let effective_toggle_shortcut = if !voice_cfg.toggle_shortcut.trim().is_empty() {
        voice_cfg.toggle_shortcut.trim().to_string()
    } else if !probe.toggle_from_wetypex.is_empty() {
        probe.toggle_from_wetypex.clone()
    } else {
        DEFAULT_TOGGLE_SHORTCUT.to_string()
    };

    WetypexStatus {
        installed: probe.installed,
        fcitx5_active_im: probe.fcitx5_active_im.clone(),
        voice_daemon_ok: probe.voice_daemon_ok,
        voice_state: probe.voice_state.clone(),
        voice_provider: probe.voice_provider.clone(),
        bound_to_voxmote: probe.voice_microphone == VIRTUAL_SOURCE_NAME,
        voice_microphone: probe.voice_microphone.clone(),
        backup_exists: probe.backup_exists,
        effective_hold_shortcut,
        effective_toggle_shortcut,
        voice_active,
    }
}

/// Pure-Rust check for whether the current process belongs to the `input` group
/// by inspecting `/proc/self/status` and `/etc/group` (avoids forking `id -Gn`).
pub fn is_in_group_pure(group_name: &str) -> bool {
    let Ok(group_file) = std::fs::read_to_string("/etc/group") else {
        return false;
    };
    let mut target_gid: Option<u32> = None;
    for line in group_file.lines() {
        let mut parts = line.split(':');
        let Some(name) = parts.next() else { continue };
        let _passwd = parts.next();
        let Some(gid_str) = parts.next() else { continue };
        if name == group_name {
            target_gid = gid_str.parse::<u32>().ok();
            break;
        }
    }
    let Some(gid) = target_gid else {
        return false;
    };

    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return false;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Groups:") {
            if rest
                .split_whitespace()
                .filter_map(|s| s.parse::<u32>().ok())
                .any(|g| g == gid)
            {
                return true;
            }
        }
    }
    false
}

/// Pure-Rust `PATH` executable lookup (avoids forking `sh -c command -v ...`).
pub fn executable_in_path(bin_name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

/// Performs live environment and permission checks (called once on startup, on CLI `--check`,
/// or explicitly via diagnostics refresh — NEVER inside `GET /api/status`).
pub async fn probe_permissions_live() -> PermissionCheck {
    let mut notes = Vec::new();

    let uinput_rw = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/uinput")
        .is_ok();
    if !uinput_rw {
        notes.push("无法读写 /dev/uinput，请运行 sudo ./scripts/setup-system-permissions.sh".into());
    }

    let in_input_group = is_in_group_pure("input");
    if !in_input_group {
        notes.push("当前用户未加入 input 组，可能无法读取 /dev/input/event*".into());
    }

    let mut input_devices_readable = false;
    if let Ok(entries) = std::fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("event")
                && std::fs::OpenOptions::new()
                    .read(true)
                    .open(entry.path())
                    .is_ok()
            {
                input_devices_readable = true;
                break;
            }
        }
    }
    if !input_devices_readable {
        notes.push("未检测到可读的 /dev/input/event* 设备，请检查 input 组权限".into());
    }

    let (pipewire_ok, bluez_ok, niri_ok) = tokio::join!(
        async {
            tokio::process::Command::new("pactl")
                .arg("info")
                .output()
                .await
                .map(|o| o.status.success())
                .unwrap_or(false)
        },
        async { bluer::Session::new().await.is_ok() },
        async {
            crate::niri::niri_command()
                .args(["msg", "version"])
                .output()
                .await
                .map(|o| o.status.success())
                .unwrap_or(false)
        }
    );

    if !pipewire_ok {
        notes.push("PipeWire / pipewire-pulse 未响应，虚拟麦克风不可用".into());
    }
    if !bluez_ok {
        notes.push("无法连接 BlueZ D-Bus，请检查 bluetooth.service".into());
    }
    if !niri_ok {
        notes.push("无法访问 Niri IPC，将仅使用全局 Profile".into());
    }

    let wetypex_ok = Path::new("/usr/bin/fcitx5-wetypex-voice").exists();
    if !wetypex_ok {
        notes.push("未检测到 /usr/bin/fcitx5-wetypex-voice".into());
    }

    let bluetoothctl_installed = executable_in_path("bluetoothctl");

    PermissionCheck {
        uinput_rw,
        in_input_group,
        input_devices_readable,
        pipewire_ok,
        bluez_ok,
        niri_ok,
        wetypex_ok,
        bluetoothctl_installed,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ttl_cache_lifecycle() {
        let mut cache = TtlCache::new(10u32, Duration::from_millis(40));
        assert!(cache.is_stale());
        assert!(!cache.is_initialized());
        assert_eq!(cache.snapshot(), 10);

        cache.update(42);
        assert!(cache.is_initialized());
        assert!(!cache.is_stale());
        assert_eq!(cache.snapshot(), 42);

        cache.invalidate();
        assert!(cache.is_stale());
        assert_eq!(cache.snapshot(), 42);

        cache.update(99);
        assert!(!cache.is_stale());
        std::thread::sleep(Duration::from_millis(50));
        assert!(cache.is_stale());
    }

    #[test]
    fn test_build_wetypex_status_overlays_live_config_without_io() {
        let probe = WetypexProbe {
            installed: true,
            fcitx5_active_im: "wetypex".into(),
            voice_daemon_ok: true,
            voice_state: "idle".into(),
            voice_provider: "original".into(),
            voice_microphone: VIRTUAL_SOURCE_NAME.into(),
            backup_exists: true,
            hold_from_wetypex: "Control+Super_L".into(),
            toggle_from_wetypex: "Control+Super+Shift_L".into(),
        };
        let mut cfg = VoiceConfig::default();
        let st1 = build_wetypex_status(&probe, &cfg, false);
        assert!(st1.bound_to_voxmote);
        assert_eq!(st1.effective_hold_shortcut, "Control+Super_L");
        assert!(!st1.voice_active);

        cfg.hold_shortcut = "Alt+Space".into();
        let st2 = build_wetypex_status(&probe, &cfg, true);
        assert_eq!(st2.effective_hold_shortcut, "Alt+Space");
        assert!(st2.voice_active);
    }

    #[test]
    fn test_executable_in_path_finds_sh() {
        assert!(executable_in_path("sh"));
        assert!(!executable_in_path("definitely_nonexistent_voxmote_binary_xyz"));
    }
}
