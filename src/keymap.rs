use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Physical button metadata for the Google Chromecast Voice Remote (G9N9N)
/// and compatible Android TV BLE remotes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ButtonDef {
    pub id: String,
    pub label: String,
    pub short_label: String,
    /// Default Linux evdev keycodes that map to this physical button.
    pub default_evdev_codes: Vec<u16>,
    /// Layout group for the visual remote UI.
    pub group: String,
}

/// Returns the active remote model's physical button definitions with verified Linux evdev codes.
pub fn default_buttons() -> Vec<ButtonDef> {
    crate::remote_model::active_remote_model().buttons()
}

/// Default evdev keycode -> button_id lookup map.
pub fn default_code_to_button_map() -> HashMap<u16, String> {
    crate::remote_model::active_remote_model().default_code_map()
}

/// Human-friendly name for common Linux evdev keycodes (matches `<linux/input-event-codes.h>`).
pub fn keycode_name(code: u16) -> String {
    match code {
        1 => "KEY_ESC".into(),
        2 => "KEY_1".into(),
        3 => "KEY_2".into(),
        4 => "KEY_3".into(),
        5 => "KEY_4".into(),
        6 => "KEY_5".into(),
        7 => "KEY_6".into(),
        8 => "KEY_7".into(),
        9 => "KEY_8".into(),
        10 => "KEY_9".into(),
        11 => "KEY_0".into(),
        12 => "KEY_MINUS".into(),
        13 => "KEY_EQUAL".into(),
        14 => "KEY_BACKSPACE".into(),
        15 => "KEY_TAB".into(),
        16 => "KEY_Q".into(),
        17 => "KEY_W".into(),
        18 => "KEY_E".into(),
        19 => "KEY_R".into(),
        20 => "KEY_T".into(),
        21 => "KEY_Y".into(),
        22 => "KEY_U".into(),
        23 => "KEY_I".into(),
        24 => "KEY_O".into(),
        25 => "KEY_P".into(),
        26 => "KEY_LEFTBRACE".into(),
        27 => "KEY_RIGHTBRACE".into(),
        28 => "KEY_ENTER".into(),
        29 => "KEY_LEFTCTRL".into(),
        30 => "KEY_A".into(),
        31 => "KEY_S".into(),
        32 => "KEY_D".into(),
        33 => "KEY_F".into(),
        34 => "KEY_G".into(),
        35 => "KEY_H".into(),
        36 => "KEY_J".into(),
        37 => "KEY_K".into(),
        38 => "KEY_L".into(),
        39 => "KEY_SEMICOLON".into(),
        40 => "KEY_APOSTROPHE".into(),
        41 => "KEY_GRAVE".into(),
        42 => "KEY_LEFTSHIFT".into(),
        43 => "KEY_BACKSLASH".into(),
        44 => "KEY_Z".into(),
        45 => "KEY_X".into(),
        46 => "KEY_C".into(),
        47 => "KEY_V".into(),
        48 => "KEY_B".into(),
        49 => "KEY_N".into(),
        50 => "KEY_M".into(),
        51 => "KEY_COMMA".into(),
        52 => "KEY_DOT".into(),
        53 => "KEY_SLASH".into(),
        54 => "KEY_RIGHTSHIFT".into(),
        56 => "KEY_LEFTALT".into(),
        57 => "KEY_SPACE".into(),
        59 => "KEY_F1".into(),
        60 => "KEY_F2".into(),
        61 => "KEY_F3".into(),
        62 => "KEY_F4".into(),
        63 => "KEY_F5".into(),
        64 => "KEY_F6".into(),
        65 => "KEY_F7".into(),
        66 => "KEY_F8".into(),
        67 => "KEY_F9".into(),
        68 => "KEY_F10".into(),
        69 => "KEY_NUMLOCK".into(),
        70 => "KEY_SCROLLLOCK".into(),
        87 => "KEY_F11".into(),
        88 => "KEY_F12".into(),
        96 => "KEY_KPENTER".into(),
        97 => "KEY_RIGHTCTRL".into(),
        99 => "KEY_SYSRQ".into(),
        100 => "KEY_RIGHTALT".into(),
        102 => "KEY_HOME".into(),
        103 => "KEY_UP".into(),
        104 => "KEY_PAGEUP".into(),
        105 => "KEY_LEFT".into(),
        106 => "KEY_RIGHT".into(),
        107 => "KEY_END".into(),
        108 => "KEY_DOWN".into(),
        109 => "KEY_PAGEDOWN".into(),
        110 => "KEY_INSERT".into(),
        111 => "KEY_DELETE".into(),
        113 => "KEY_MUTE".into(),
        114 => "KEY_VOLUMEDOWN".into(),
        115 => "KEY_VOLUMEUP".into(),
        116 => "KEY_POWER".into(),
        119 => "KEY_PAUSE".into(),
        125 => "KEY_LEFTMETA".into(),
        126 => "KEY_RIGHTMETA".into(),
        139 => "KEY_MENU".into(),
        142 => "KEY_SLEEP".into(),
        152 => "KEY_COFFEE / KEY_SCREENLOCK (G9N9N Power)".into(),
        158 => "KEY_BACK".into(),
        163 => "KEY_NEXTSONG".into(),
        164 => "KEY_PLAYPAUSE".into(),
        165 => "KEY_PREVIOUSSONG".into(),
        166 => "KEY_STOPCD".into(),
        172 => "KEY_HOMEPAGE".into(),
        174 => "KEY_EXIT".into(),
        217 => "KEY_SEARCH".into(),
        226 => "KEY_MEDIA".into(),
        352 => "KEY_OK".into(),
        353 => "KEY_SELECT".into(),
        366 => "KEY_PVR".into(),
        377 => "KEY_TV".into(),
        393 => "KEY_VIDEO".into(),
        426 => "KEY_DATABASE (G9N9N Input)".into(),
        580 => "KEY_APPSELECT".into(),
        582 => "KEY_VOICECOMMAND".into(),
        583 => "KEY_ASSISTANT".into(),
        588 => "KEY_CAMERA_ACCESS_ENABLE (G9N9N YouTube)".into(),
        589 => "KEY_CAMERA_ACCESS_DISABLE (G9N9N Netflix)".into(),
        other => format!("KEY_{other}"),
    }
}

/// Parses a single key token (case-insensitive, supports Fcitx5 & human forms like
/// `Ctrl`, `Control`, `Win`, `Super`, `Super_L`, `Shift`, `Alt`, `KEY_ENTER`, `Enter`, `a`, `F11`, etc.)
/// into a Linux evdev keycode.
pub fn parse_key_token(token: &str) -> Option<u16> {
    let raw = token.trim();
    if raw.is_empty() {
        return None;
    }
    // Allow direct numeric codes like "KEY_588" or "588"
    if let Ok(num) = raw.parse::<u16>() {
        return Some(num);
    }
    let upper = raw.to_ascii_uppercase();
    let stripped = upper.strip_prefix("KEY_").unwrap_or(&upper);

    match stripped {
        "ESC" | "ESCAPE" => Some(1),
        "1" => Some(2),
        "2" => Some(3),
        "3" => Some(4),
        "4" => Some(5),
        "5" => Some(6),
        "6" => Some(7),
        "7" => Some(8),
        "8" => Some(9),
        "9" => Some(10),
        "0" => Some(11),
        "MINUS" | "-" => Some(12),
        "EQUAL" | "EQUALS" | "=" => Some(13),
        "BACKSPACE" | "BS" => Some(14),
        "TAB" => Some(15),
        "Q" => Some(16),
        "W" => Some(17),
        "E" => Some(18),
        "R" => Some(19),
        "T" => Some(20),
        "Y" => Some(21),
        "U" => Some(22),
        "I" => Some(23),
        "O" => Some(24),
        "P" => Some(25),
        "LEFTBRACE" | "BRACKETLEFT" | "[" => Some(26),
        "RIGHTBRACE" | "BRACKETRIGHT" | "]" => Some(27),
        "ENTER" | "RETURN" => Some(28),
        "CTRL" | "CONTROL" | "LEFTCTRL" | "CONTROL_L" | "LCTRL" => Some(29),
        "A" => Some(30),
        "S" => Some(31),
        "D" => Some(32),
        "F" => Some(33),
        "G" => Some(34),
        "H" => Some(35),
        "J" => Some(36),
        "K" => Some(37),
        "L" => Some(38),
        "SEMICOLON" | ";" => Some(39),
        "APOSTROPHE" | "QUOTE" | "'" => Some(40),
        "GRAVE" | "BACKQUOTE" | "TILDE" | "`" => Some(41),
        "SHIFT" | "LEFTSHIFT" | "SHIFT_L" | "LSHIFT" => Some(42),
        "BACKSLASH" | "\\" => Some(43),
        "Z" => Some(44),
        "X" => Some(45),
        "C" => Some(46),
        "V" => Some(47),
        "B" => Some(48),
        "N" => Some(49),
        "M" => Some(50),
        "COMMA" | "," => Some(51),
        "DOT" | "PERIOD" | "." => Some(52),
        "SLASH" | "/" => Some(53),
        "RIGHTSHIFT" | "SHIFT_R" | "RSHIFT" => Some(54),
        "ALT" | "LEFTALT" | "ALT_L" | "LALT" => Some(56),
        "SPACE" => Some(57),
        "CAPSLOCK" => Some(58),
        "F1" => Some(59),
        "F2" => Some(60),
        "F3" => Some(61),
        "F4" => Some(62),
        "F5" => Some(63),
        "F6" => Some(64),
        "F7" => Some(65),
        "F8" => Some(66),
        "F9" => Some(67),
        "F10" => Some(68),
        "NUMLOCK" => Some(69),
        "SCROLLLOCK" => Some(70),
        "F11" => Some(87),
        "F12" => Some(88),
        "RIGHTCTRL" | "CONTROL_R" | "RCTRL" => Some(97),
        "PRINT" | "PRINTSCREEN" | "SYSRQ" => Some(99),
        "RIGHTALT" | "ALT_R" | "RALT" => Some(100),
        "HOME" => Some(102),
        "UP" | "ARROWUP" => Some(103),
        "PAGEUP" | "PGUP" | "PRIOR" => Some(104),
        "LEFT" | "ARROWLEFT" => Some(105),
        "RIGHT" | "ARROWRIGHT" => Some(106),
        "END" => Some(107),
        "DOWN" | "ARROWDOWN" => Some(108),
        "PAGEDOWN" | "PGDN" | "NEXT" => Some(109),
        "INSERT" | "INS" => Some(110),
        "DELETE" | "DEL" => Some(111),
        "MUTE" | "AUDIOMUTE" | "AUDIOVOLUMEMUTE" => Some(113),
        "VOLUMEDOWN" | "VOLDOWN" | "AUDIOVOLUMEDOWN" => Some(114),
        "VOLUMEUP" | "VOLUP" | "AUDIOVOLUMEUP" => Some(115),
        "POWER" => Some(116),
        "PAUSE" | "BREAK" => Some(119),
        "WIN" | "SUPER" | "META" | "MOD" | "LEFTMETA" | "SUPER_L" | "META_L" | "LMETA" => {
            Some(125)
        }
        "RIGHTMETA" | "SUPER_R" | "META_R" | "RMETA" => Some(126),
        "MENU" | "CONTEXTMENU" => Some(139),
        "COFFEE" | "SCREENLOCK" => Some(152),
        "BACK" => Some(158),
        "NEXTSONG" | "MEDIANEXT" | "MEDIATRACKNEXT" => Some(163),
        "PLAYPAUSE" | "MEDIAPLAYPAUSE" => Some(164),
        "PREVSONG" | "PREVIOUSSONG" | "MEDIAPREV" | "MEDIATRACKPREVIOUS" => Some(165),
        "STOPCD" | "STOP" | "MEDIASTOP" => Some(166),
        "HOMEPAGE" => Some(172),
        "SEARCH" => Some(217),
        "OK" => Some(352),
        "SELECT" => Some(353),
        "TV" => Some(377),
        "DATABASE" => Some(426),
        "VOICECOMMAND" => Some(582),
        "ASSISTANT" => Some(583),
        other => other.parse::<u16>().ok(),
    }
}

/// Parses a shortcut expression like `"Ctrl+Win"`, `"Control+Super_L+Shift"`, or `"Ctrl + Shift + V"`
/// into a deduplicated ordered list of Linux evdev keycodes (modifiers first).
pub fn parse_shortcut(expr: &str) -> Result<Vec<u16>, String> {
    let mut codes = Vec::new();
    for part in expr.split('+') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let code = parse_key_token(token)
            .ok_or_else(|| format!("无法识别的按键名称: {token:?} (完整表达式: {expr:?})"))?;
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    if codes.is_empty() {
        return Err(format!("快捷键表达式为空: {expr:?}"));
    }
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_shortcut_common_and_fcitx_forms() {
        assert_eq!(parse_shortcut("Ctrl+Win").unwrap(), vec![29, 125]);
        assert_eq!(
            parse_shortcut("Control+Super_L+Shift").unwrap(),
            vec![29, 125, 42]
        );
        assert_eq!(parse_shortcut("Ctrl + Shift + V").unwrap(), vec![29, 42, 47]);
        assert_eq!(parse_shortcut("Alt+Left").unwrap(), vec![56, 105]);
        assert_eq!(parse_shortcut("Enter").unwrap(), vec![28]);
        assert_eq!(parse_shortcut("RightAlt").unwrap(), vec![100]);
        assert!(parse_shortcut("").is_err());
        assert!(parse_shortcut("Ctrl+NotAKey").is_err());
    }

    #[test]
    fn test_default_buttons_cover_g9n9n() {
        let map = default_code_to_button_map();
        assert_eq!(map.get(&353).map(String::as_str), Some("dpad_center"));
        assert_eq!(map.get(&588).map(String::as_str), Some("youtube"));
        assert_eq!(map.get(&589).map(String::as_str), Some("netflix"));
        assert_eq!(map.get(&583).map(String::as_str), Some("voice"));
        assert_eq!(map.get(&158).map(String::as_str), Some("back"));
        assert_eq!(map.get(&174).map(String::as_str), Some("back"));
        assert_eq!(map.get(&172).map(String::as_str), Some("home"));
        assert_eq!(map.get(&580).map(String::as_str), Some("home"));
        assert_eq!(map.get(&426).map(String::as_str), Some("input"));
        assert_eq!(map.get(&377).map(String::as_str), Some("input"));
        assert_eq!(map.get(&393).map(String::as_str), Some("input"));
        assert_eq!(map.get(&152).map(String::as_str), Some("power"));
        assert_eq!(map.get(&116).map(String::as_str), Some("power"));
        assert_eq!(map.get(&142).map(String::as_str), Some("power"));
        assert!(keycode_name(152).contains("KEY_COFFEE"));
        assert!(keycode_name(426).contains("KEY_DATABASE"));
    }

    #[test]
    fn test_parse_all_reference_sheet_and_preset_shortcuts() {
        let shortcuts = [
            // 常用编辑
            "Ctrl+C",
            "Ctrl+V",
            "Ctrl+A",
            "Ctrl+Z",
            "Ctrl+Shift+Z",
            "Enter",
            "Shift+Enter",
            "Backspace",
            "Delete",
            "Esc",
            "Space",
            "Tab",
            "Shift+Tab",
            // 浏览器
            "Ctrl+W",
            "Ctrl+Shift+T",
            "Ctrl+T",
            "Ctrl+Tab",
            "Ctrl+Shift+Tab",
            "Ctrl+L",
            "Ctrl+R",
            "Alt+Left",
            "Alt+Right",
            "PageUp",
            "PageDown",
            "Home",
            "End",
            "F",
            // 终端 / AI 编程
            "Ctrl+Shift+V",
            "Ctrl+Shift+C",
            "Ctrl+U",
            "Ctrl+D",
            // 媒体与音量
            "PlayPause",
            "NextSong",
            "PrevSong",
            "StopCD",
            "VolumeUp",
            "VolumeDown",
            "Mute",
            // 修饰键、功能键、导航键、符号键
            "Ctrl",
            "Alt",
            "Shift",
            "Super",
            "Win",
            "Super+Q",
            "Up",
            "Down",
            "Left",
            "Right",
            "Insert",
            "CapsLock",
            "PrintScreen",
            "ScrollLock",
            "Pause",
            "Menu",
            "F1",
            "F2",
            "F3",
            "F4",
            "F5",
            "F6",
            "F7",
            "F8",
            "F9",
            "F10",
            "F11",
            "F12",
            "Minus",
            "Equal",
            "BracketLeft",
            "BracketRight",
            "Semicolon",
            "Quote",
            "Backquote",
            "Backslash",
            "Comma",
            "Period",
            "Slash",
        ];
        for expr in shortcuts {
            let parsed = parse_shortcut(expr)
                .unwrap_or_else(|e| panic!("reference shortcut {expr:?} failed to parse: {e}"));
            assert!(!parsed.is_empty(), "empty parse for {expr:?}");
        }
        assert_eq!(parse_shortcut("PrevSong").unwrap(), vec![165]);
        assert_eq!(parse_shortcut("NextSong").unwrap(), vec![163]);
        assert_eq!(parse_shortcut("PlayPause").unwrap(), vec![164]);
        assert_eq!(parse_shortcut("PageUp").unwrap(), vec![104]);
        assert_eq!(parse_shortcut("PageDown").unwrap(), vec![109]);
        assert_eq!(parse_shortcut("Home").unwrap(), vec![102]);
        assert_eq!(parse_shortcut("End").unwrap(), vec![107]);
        assert_eq!(parse_shortcut("Mute").unwrap(), vec![113]);
        assert_eq!(parse_shortcut("F").unwrap(), vec![33]);
        assert_eq!(parse_shortcut("Ctrl+Shift+T").unwrap(), vec![29, 42, 20]);
        assert_eq!(parse_shortcut("Ctrl+U").unwrap(), vec![29, 22]);
    }
}
