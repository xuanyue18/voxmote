use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Voice input trigger mode for the remote voice button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceMode {
    /// Hold to talk: hold voice key -> start ATVV + hold wetypex shortcut, release -> stop & commit.
    #[default]
    Hold,
    /// Toggle: press once to start, press again to stop & commit.
    Toggle,
}

/// A single step inside a macro sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MacroStep {
    Shortcut { keys: String },
    Delay { ms: u64 },
}

/// Configurable action bound to a button's short press or long press.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Do nothing.
    #[default]
    None,
    /// Trigger voice input following global voice mode (Hold or Toggle).
    VoiceInput {
        #[serde(default)]
        mode: Option<VoiceMode>,
    },
    /// Emit a single key or key combination via `/dev/uinput`.
    Shortcut { keys: String },
    /// Execute a multi-step keyboard macro sequence via `/dev/uinput`.
    Macro { steps: Vec<MacroStep> },
    /// Execute a Niri compositor action (`niri msg action <args>`).
    Niri { command: String },
    /// Execute a shell command asynchronously (`sh -c <command>`).
    Shell { command: String },
}

/// Per-button action mapping (short press + optional long press).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonBinding {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub short_press: Action,
    #[serde(default)]
    pub long_press: Option<Action>,
}

/// Application-specific profile matched against Niri focused window `app_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Whether this is the fallback global profile.
    #[serde(default)]
    pub is_default: bool,
    /// Regex or case-insensitive substring patterns matched against Niri `app_id`.
    #[serde(default)]
    pub app_id_patterns: Vec<String>,
    /// Map of physical button ID (`dpad_up`, `voice`, `youtube`, etc.) -> binding.
    #[serde(default)]
    pub bindings: HashMap<String, ButtonBinding>,
}

impl Profile {
    /// Returns true if `app_id` matches any pattern in `app_id_patterns`.
    /// Each pattern is first attempted as a case-insensitive regex; if invalid regex,
    /// falls back to case-insensitive substring match.
    pub fn matches_app_id(&self, app_id: &str) -> bool {
        if app_id.is_empty() {
            return false;
        }
        let app_lower = app_id.to_ascii_lowercase();
        for pat in &self.app_id_patterns {
            let trimmed = pat.trim();
            if trimmed.is_empty() {
                continue;
            }
            match Regex::new(&format!("(?i){trimmed}")) {
                Ok(re) => {
                    if re.is_match(app_id) {
                        return true;
                    }
                }
                Err(_) => {
                    if app_lower.contains(&trimmed.to_ascii_lowercase()) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Remote hardware & evdev discovery configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceConfig {
    /// Optional explicit Bluetooth MAC address (e.g. `AA:BB:CC:DD:EE:FF`). Empty = auto-detect ATVV remote.
    #[serde(default)]
    pub bluetooth_mac: String,
    /// Optional explicit evdev device name substring override. Empty = auto-match Chromecast/Google/ATVV remote.
    #[serde(default)]
    pub evdev_name_match: String,
    /// Exclusive EVIOCGRAB on the remote's evdev node so raw keys don't leak to desktop apps.
    #[serde(default = "default_true")]
    pub exclusive_grab: bool,
    /// Long press threshold in milliseconds.
    #[serde(default = "default_long_press_ms")]
    pub long_press_ms: u64,
    /// Custom evdev keycode -> physical button_id overrides (captured via UI).
    #[serde(default)]
    pub keycode_overrides: HashMap<u16, String>,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            bluetooth_mac: String::new(),
            evdev_name_match: String::new(),
            exclusive_grab: true,
            long_press_ms: default_long_press_ms(),
            keycode_overrides: HashMap::new(),
        }
    }
}

/// Voice input & ATVV audio settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceConfig {
    /// Hold-to-talk or click-to-toggle.
    #[serde(default)]
    pub mode: VoiceMode,
    /// Override hold shortcut (empty = read `voice_hold_key` from wetypex.json, fallback `Ctrl+Win`).
    #[serde(default)]
    pub hold_shortcut: String,
    /// Override toggle shortcut (empty = read `voice_launch_key` from wetypex.json, fallback `Ctrl+Win+Shift`).
    #[serde(default)]
    pub toggle_shortcut: String,
    /// Also trigger fcitx5-wetypex when ATVV hardware audio starts/stops (useful if G9N9N voice key doesn't emit evdev or is handled purely via BLE).
    #[serde(default = "default_true")]
    pub trigger_wetypex_on_atvv_audio: bool,
    /// Software gain multiplier applied to decoded ATVV ADPCM PCM (remote mics are often quiet).
    #[serde(default = "default_gain")]
    pub audio_gain: f32,
    /// Enable low-pass + declip audio filter on ADPCM output.
    #[serde(default = "default_true")]
    pub audio_filter: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            mode: VoiceMode::Hold,
            hold_shortcut: String::new(),
            toggle_shortcut: String::new(),
            trigger_wetypex_on_atvv_audio: true,
            audio_gain: default_gain(),
            audio_filter: true,
        }
    }
}

/// Web server settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
        }
    }
}

/// Root configuration persisted at `~/.config/voxmote/config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub device: DeviceConfig,
    #[serde(default)]
    pub voice: VoiceConfig,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<Profile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: default_version(),
            server: ServerConfig::default(),
            device: DeviceConfig::default(),
            voice: VoiceConfig::default(),
            profiles: default_profiles(),
        }
    }
}

fn default_version() -> u32 {
    1
}
fn default_true() -> bool {
    true
}
fn default_long_press_ms() -> u64 {
    450
}
fn default_gain() -> f32 {
    2.2
}
fn default_bind() -> String {
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    18920
}

fn b(label: &str, short_press: Action, long_press: Option<Action>) -> ButtonBinding {
    ButtonBinding {
        label: Some(label.into()),
        short_press,
        long_press,
    }
}

fn sc(keys: &str) -> Action {
    Action::Shortcut { keys: keys.into() }
}

fn niri(command: &str) -> Action {
    Action::Niri {
        command: command.into(),
    }
}

/// Generates practical Chinese preset profiles (`default`, `terminal-ai`, `browser`).
pub fn default_profiles() -> Vec<Profile> {
    let mut def = HashMap::new();
    def.insert("voice".into(), b("语音输入", Action::VoiceInput { mode: None }, None));
    def.insert("dpad_center".into(), b("确认 / 空格", sc("Enter"), Some(sc("Space"))));
    def.insert(
        "dpad_up".into(),
        b("上 / 上方工作区", sc("Up"), Some(niri("focus-workspace-up"))),
    );
    def.insert(
        "dpad_down".into(),
        b("下 / 下方工作区", sc("Down"), Some(niri("focus-workspace-down"))),
    );
    def.insert(
        "dpad_left".into(),
        b("左 / 左侧窗口", sc("Left"), Some(niri("focus-column-left"))),
    );
    def.insert(
        "dpad_right".into(),
        b("右 / 右侧窗口", sc("Right"), Some(niri("focus-column-right"))),
    );
    def.insert("back".into(), b("取消 / 撤销", sc("Esc"), Some(sc("Ctrl+Z"))));
    def.insert(
        "home".into(),
        b(
            "窗口总览 / 最大化",
            niri("toggle-overview"),
            Some(niri("maximize-column")),
        ),
    );
    def.insert(
        "mute".into(),
        b("静音 / 播放暂停", sc("Mute"), Some(sc("PlayPause"))),
    );
    def.insert(
        "vol_up".into(),
        b("音量+ / 下一曲", sc("VolumeUp"), Some(sc("NextSong"))),
    );
    def.insert(
        "vol_down".into(),
        b("音量- / 上一曲", sc("VolumeDown"), Some(sc("PrevSong"))),
    );
    def.insert("youtube".into(), b("复制 / 全选", sc("Ctrl+C"), Some(sc("Ctrl+A"))));
    def.insert(
        "netflix".into(),
        b("粘贴 / 重做", sc("Ctrl+V"), Some(sc("Ctrl+Shift+Z"))),
    );
    def.insert(
        "power".into(),
        b(
            "全屏 / 关闭窗口",
            niri("fullscreen-window"),
            Some(niri("close-window")),
        ),
    );
    def.insert(
        "input".into(),
        b(
            "切右窗口 / 切左窗口",
            niri("focus-column-right"),
            Some(niri("focus-column-left")),
        ),
    );

    let mut term = HashMap::new();
    term.insert("voice".into(), b("语音输入", Action::VoiceInput { mode: None }, None));
    term.insert(
        "dpad_center".into(),
        b("回车发送 / 换行", sc("Enter"), Some(sc("Shift+Enter"))),
    );
    term.insert(
        "dpad_up".into(),
        b("历史上一条 / 上方工作区", sc("Up"), Some(niri("focus-workspace-up"))),
    );
    term.insert(
        "dpad_down".into(),
        b("历史下一条 / 下方工作区", sc("Down"), Some(niri("focus-workspace-down"))),
    );
    term.insert(
        "dpad_left".into(),
        b("左移 / 左侧窗口", sc("Left"), Some(niri("focus-column-left"))),
    );
    term.insert(
        "dpad_right".into(),
        b("右移 / 右侧窗口", sc("Right"), Some(niri("focus-column-right"))),
    );
    term.insert("back".into(), b("取消 / 中断", sc("Esc"), Some(sc("Ctrl+C"))));
    term.insert(
        "home".into(),
        b(
            "窗口总览 / 最大化",
            niri("toggle-overview"),
            Some(niri("maximize-column")),
        ),
    );
    term.insert(
        "mute".into(),
        b("静音 / 播放暂停", sc("Mute"), Some(sc("PlayPause"))),
    );
    term.insert(
        "vol_up".into(),
        b("音量+ / 下一曲", sc("VolumeUp"), Some(sc("NextSong"))),
    );
    term.insert(
        "vol_down".into(),
        b("音量- / 上一曲", sc("VolumeDown"), Some(sc("PrevSong"))),
    );
    term.insert(
        "youtube".into(),
        b("Tab 补全 / 切换 AI 模式", sc("Tab"), Some(sc("Shift+Tab"))),
    );
    term.insert(
        "netflix".into(),
        b("终端粘贴 / 清屏", sc("Ctrl+Shift+V"), Some(sc("Ctrl+L"))),
    );
    term.insert(
        "power".into(),
        b("退格 / 清空当前行", sc("Backspace"), Some(sc("Ctrl+U"))),
    );
    term.insert(
        "input".into(),
        b(
            "切右窗口 / 切左窗口",
            niri("focus-column-right"),
            Some(niri("focus-column-left")),
        ),
    );

    let mut browser = HashMap::new();
    browser.insert("voice".into(), b("语音输入", Action::VoiceInput { mode: None }, None));
    browser.insert(
        "dpad_center".into(),
        b("播放暂停 / 视频全屏", sc("Space"), Some(sc("F"))),
    );
    browser.insert(
        "dpad_up".into(),
        b("向上翻页 / 回顶部", sc("PageUp"), Some(sc("Home"))),
    );
    browser.insert(
        "dpad_down".into(),
        b("向下翻页 / 到底部", sc("PageDown"), Some(sc("End"))),
    );
    browser.insert(
        "dpad_left".into(),
        b("快退 / 上个标签", sc("Left"), Some(sc("Ctrl+Shift+Tab"))),
    );
    browser.insert(
        "dpad_right".into(),
        b("快进 / 下个标签", sc("Right"), Some(sc("Ctrl+Tab"))),
    );
    browser.insert(
        "back".into(),
        b("网页后退 / 前进", sc("Alt+Left"), Some(sc("Alt+Right"))),
    );
    browser.insert(
        "home".into(),
        b("窗口总览 / 刷新页面", niri("toggle-overview"), Some(sc("Ctrl+R"))),
    );
    browser.insert(
        "mute".into(),
        b("静音 / 播放暂停", sc("Mute"), Some(sc("PlayPause"))),
    );
    browser.insert(
        "vol_up".into(),
        b("音量+ / 下一曲", sc("VolumeUp"), Some(sc("NextSong"))),
    );
    browser.insert(
        "vol_down".into(),
        b("音量- / 上一曲", sc("VolumeDown"), Some(sc("PrevSong"))),
    );
    browser.insert(
        "youtube".into(),
        b("上个标签 / 新建标签", sc("Ctrl+Shift+Tab"), Some(sc("Ctrl+T"))),
    );
    browser.insert(
        "netflix".into(),
        b("下个标签 / 恢复标签", sc("Ctrl+Tab"), Some(sc("Ctrl+Shift+T"))),
    );
    browser.insert(
        "power".into(),
        b("关闭标签 / 关闭窗口", sc("Ctrl+W"), Some(niri("close-window"))),
    );
    browser.insert(
        "input".into(),
        b(
            "切右窗口 / 切左窗口",
            niri("focus-column-right"),
            Some(niri("focus-column-left")),
        ),
    );

    vec![
        Profile {
            id: "default".into(),
            name: "全局默认".into(),
            description: "万能语音遥控 + Niri 窗口与媒体控制".into(),
            is_default: true,
            app_id_patterns: vec![],
            bindings: def,
        },
        Profile {
            id: "terminal-ai".into(),
            name: "终端与 AI 编程".into(),
            description: "专为语音写 Prompt 与操控终端/编辑器优化：回车发送、换行、清行、切模式".into(),
            is_default: false,
            app_id_patterns: vec![
                "kitty".into(),
                "foot".into(),
                "alacritty".into(),
                "wezterm".into(),
                "ghostty".into(),
                "^code".into(),
                "cursor".into(),
                "orca".into(),
                "zed".into(),
                "konsole".into(),
                "gnome-terminal".into(),
            ],
            bindings: term,
        },
        Profile {
            id: "browser".into(),
            name: "浏览器".into(),
            description: "躺刷网页/文档/B站/YouTube：翻页、快进快退、播放全屏、切关标签".into(),
            is_default: false,
            app_id_patterns: vec![
                "firefox".into(),
                "chromium".into(),
                "google-chrome".into(),
                "chrome".into(),
                "brave".into(),
                "vivaldi".into(),
                "zen".into(),
                "edge".into(),
                "librewolf".into(),
            ],
            bindings: browser,
        },
    ]
}

impl AppConfig {
    /// Resolve the active profile for a given Niri `app_id`.
    /// Non-default profiles are tested in order; falls back to the default profile (or first profile).
    pub fn resolve_profile(&self, app_id: &str) -> Option<&Profile> {
        for profile in &self.profiles {
            if !profile.is_default && profile.matches_app_id(app_id) {
                return Some(profile);
            }
        }
        self.profiles
            .iter()
            .find(|p| p.is_default || p.id == "default")
            .or_else(|| self.profiles.first())
    }

    /// Build the effective evdev keycode -> physical button_id map (defaults + user overrides).
    pub fn effective_code_map(&self) -> HashMap<u16, String> {
        let mut map = crate::keymap::default_code_to_button_map();
        for (&code, btn_id) in &self.device.keycode_overrides {
            map.insert(code, btn_id.clone());
        }
        map
    }

    /// Reset the three built-in preset profiles (`default`, `terminal-ai`, `browser`) to the
    /// latest recommended bindings while preserving device config, voice config, keycode
    /// overrides, and any user-created custom profiles.
    pub fn reset_default_profiles(&mut self) {
        let presets = default_profiles();
        let builtin_ids: Vec<String> = presets.iter().map(|p| p.id.clone()).collect();
        let custom_profiles: Vec<Profile> = self
            .profiles
            .iter()
            .filter(|p| !builtin_ids.contains(&p.id))
            .cloned()
            .map(|mut p| {
                p.is_default = false;
                p
            })
            .collect();

        let mut merged = presets;
        merged.extend(custom_profiles);
        self.profiles = merged;
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("voxmote");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/voxmote")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load_or_create_config(path: &Path) -> Result<AppConfig> {
    if path.exists() {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("读取配置文件失败: {}", path.display()))?;
        let mut cfg: AppConfig = serde_json::from_str(&raw)
            .with_context(|| format!("解析配置文件失败: {}", path.display()))?;
        if cfg.profiles.is_empty() {
            cfg.profiles = default_profiles();
        }
        Ok(cfg)
    } else {
        let cfg = AppConfig::default();
        save_config(path, &cfg)?;
        Ok(cfg)
    }
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建配置目录失败: {}", parent.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(cfg)?;
    std::fs::write(&tmp, format!("{data}\n"))
        .with_context(|| format!("写入临时配置失败: {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("原子替换配置失败: {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profile_matching() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.resolve_profile("orca").unwrap().id, "terminal-ai");
        assert_eq!(cfg.resolve_profile("com.mitchellh.ghostty").unwrap().id, "terminal-ai");
        assert_eq!(cfg.resolve_profile("Code").unwrap().id, "terminal-ai");
        assert_eq!(cfg.resolve_profile("firefox").unwrap().id, "browser");
        assert_eq!(cfg.resolve_profile("org.chromium.Chromium").unwrap().id, "browser");
        assert_eq!(cfg.resolve_profile("org.gnome.Nautilus").unwrap().id, "default");
        assert_eq!(cfg.resolve_profile("").unwrap().id, "default");
    }

    #[test]
    fn test_invalid_regex_falls_back_to_substring() {
        let p = Profile {
            id: "custom".into(),
            name: "Custom".into(),
            description: String::new(),
            is_default: false,
            app_id_patterns: vec!["[broken".into()],
            bindings: HashMap::new(),
        };
        assert!(p.matches_app_id("my-[broken-app"));
        assert!(!p.matches_app_id("other-app"));
    }

    #[test]
    fn test_config_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let cfg = AppConfig::default();
        save_config(&path, &cfg).unwrap();
        let loaded = load_or_create_config(&path).unwrap();
        assert_eq!(loaded.profiles.len(), cfg.profiles.len());
        assert_eq!(loaded.server.port, 18920);
    }

    #[test]
    fn test_default_profiles_all_shortcuts_parse_and_cover_15_buttons() {
        let profiles = default_profiles();
        assert_eq!(profiles.len(), 3);
        let expected_buttons = crate::keymap::default_buttons();
        assert_eq!(expected_buttons.len(), 15);

        for profile in &profiles {
            for btn in &expected_buttons {
                let binding = profile.bindings.get(&btn.id).unwrap_or_else(|| {
                    panic!("profile {} missing binding for {}", profile.id, btn.id)
                });
                for action in std::iter::once(&binding.short_press)
                    .chain(binding.long_press.iter())
                {
                    match action {
                        Action::Shortcut { keys } => {
                            crate::keymap::parse_shortcut(keys).unwrap_or_else(|e| {
                                panic!(
                                    "profile {} button {} invalid shortcut {keys:?}: {e}",
                                    profile.id, btn.id
                                )
                            });
                        }
                        Action::Macro { steps } => {
                            for step in steps {
                                if let MacroStep::Shortcut { keys } = step {
                                    crate::keymap::parse_shortcut(keys).unwrap();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn test_reset_default_profiles_preserves_device_voice_and_custom_profiles() {
        let mut cfg = AppConfig::default();
        cfg.device.bluetooth_mac = "AA:BB:CC:DD:EE:FF".into();
        cfg.device.keycode_overrides.insert(115, "vol_up".into());
        cfg.voice.audio_gain = 3.4;
        cfg.voice.mode = VoiceMode::Toggle;

        // Mutate a built-in profile
        if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == "browser") {
            p.bindings.clear();
        }
        // Add a custom user profile
        cfg.profiles.push(Profile {
            id: "my-custom".into(),
            name: "我的剪辑".into(),
            description: "自定义".into(),
            is_default: false,
            app_id_patterns: vec!["kdenlive".into()],
            bindings: HashMap::new(),
        });

        cfg.reset_default_profiles();

        assert_eq!(cfg.profiles.len(), 4);
        assert_eq!(cfg.profiles[0].id, "default");
        assert_eq!(cfg.profiles[1].id, "terminal-ai");
        assert_eq!(cfg.profiles[2].id, "browser");
        assert_eq!(cfg.profiles[3].id, "my-custom");
        assert_eq!(cfg.profiles[2].bindings.len(), 15);
        assert_eq!(cfg.device.bluetooth_mac, "AA:BB:CC:DD:EE:FF");
        assert_eq!(cfg.device.keycode_overrides.get(&115).map(String::as_str), Some("vol_up"));
        assert!((cfg.voice.audio_gain - 3.4).abs() < 1e-5);
        assert_eq!(cfg.voice.mode, VoiceMode::Toggle);
    }
}
