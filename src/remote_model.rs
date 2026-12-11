//! Extensible physical remote hardware model registry.
//!
//! Decouples physical remote layout & default evdev keycode mappings from the input engine
//! and Web UI, making it straightforward to add additional Android TV / BLE remote models.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::keymap::ButtonDef;

/// Serializable descriptor exposed to the Web UI for rendering the active remote model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteModelMeta {
    pub id: String,
    pub name: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
}

/// Strategy trait describing a physical remote control model.
pub trait RemoteModel: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn vendor_product(&self) -> Option<(u16, u16)>;
    fn buttons(&self) -> Vec<ButtonDef>;

    fn meta(&self) -> RemoteModelMeta {
        let vp = self.vendor_product();
        RemoteModelMeta {
            id: self.id().into(),
            name: self.name().into(),
            vendor_id: vp.map(|(v, _)| v),
            product_id: vp.map(|(_, p)| p),
        }
    }

    fn default_code_map(&self) -> HashMap<u16, String> {
        let mut map = HashMap::new();
        for btn in self.buttons() {
            for code in btn.default_evdev_codes {
                map.insert(code, btn.id.clone());
            }
        }
        map
    }
}

/// Google Chromecast with Google TV Voice Remote (`G9N9N`, Bluetooth HID `18d1:9450`).
pub struct G9n9nModel;

pub static G9N9N_MODEL: G9n9nModel = G9n9nModel;

/// Returns the active remote model implementation.
pub fn active_remote_model() -> &'static dyn RemoteModel {
    &G9N9N_MODEL
}

impl RemoteModel for G9n9nModel {
    fn id(&self) -> &'static str {
        "google-g9n9n"
    }

    fn name(&self) -> &'static str {
        "Google Chromecast Remote (G9N9N)"
    }

    fn vendor_product(&self) -> Option<(u16, u16)> {
        Some((0x18d1, 0x9450))
    }

    fn buttons(&self) -> Vec<ButtonDef> {
        vec![
            ButtonDef {
                id: "dpad_up".into(),
                label: "方向上".into(),
                short_label: "上".into(),
                default_evdev_codes: vec![103], // KEY_UP
                group: "dpad".into(),
            },
            ButtonDef {
                id: "dpad_down".into(),
                label: "方向下".into(),
                short_label: "下".into(),
                default_evdev_codes: vec![108], // KEY_DOWN
                group: "dpad".into(),
            },
            ButtonDef {
                id: "dpad_left".into(),
                label: "方向左".into(),
                short_label: "左".into(),
                default_evdev_codes: vec![105], // KEY_LEFT
                group: "dpad".into(),
            },
            ButtonDef {
                id: "dpad_right".into(),
                label: "方向右".into(),
                short_label: "右".into(),
                default_evdev_codes: vec![106], // KEY_RIGHT
                group: "dpad".into(),
            },
            ButtonDef {
                id: "dpad_center".into(),
                label: "确认 (OK)".into(),
                short_label: "OK".into(),
                // G9N9N sends KEY_SELECT (353); compatible remotes may emit KEY_OK (352) / KEY_ENTER (28)
                default_evdev_codes: vec![353, 352, 28, 96],
                group: "dpad".into(),
            },
            ButtonDef {
                id: "back".into(),
                label: "返回".into(),
                short_label: "返回".into(),
                default_evdev_codes: vec![158, 1, 174], // KEY_BACK, KEY_ESC, KEY_EXIT
                group: "nav".into(),
            },
            ButtonDef {
                id: "voice".into(),
                label: "语音键".into(),
                short_label: "语音".into(),
                // KEY_ASSISTANT (583), KEY_VOICECOMMAND (582), KEY_SEARCH (217)
                default_evdev_codes: vec![583, 582, 217],
                group: "nav".into(),
            },
            ButtonDef {
                id: "home".into(),
                label: "主页".into(),
                short_label: "主页".into(),
                default_evdev_codes: vec![172, 102, 580], // KEY_HOMEPAGE, KEY_HOME, KEY_APPSELECT
                group: "nav".into(),
            },
            ButtonDef {
                id: "mute".into(),
                label: "静音".into(),
                short_label: "静音".into(),
                default_evdev_codes: vec![113], // KEY_MUTE
                group: "nav".into(),
            },
            ButtonDef {
                id: "youtube".into(),
                label: "YouTube".into(),
                short_label: "YT".into(),
                // G9N9N vendor usage 0x077 -> Linux keycode 588
                default_evdev_codes: vec![588, 398],
                group: "app".into(),
            },
            ButtonDef {
                id: "netflix".into(),
                label: "Netflix".into(),
                short_label: "NF".into(),
                // G9N9N vendor usage 0x078 -> Linux keycode 589
                default_evdev_codes: vec![589, 399],
                group: "app".into(),
            },
            ButtonDef {
                id: "power".into(),
                label: "电源".into(),
                short_label: "电源".into(),
                // G9N9N BLE HID Consumer usage 0x019E -> Linux KEY_COFFEE / KEY_SCREENLOCK (152);
                // compatible remotes may emit KEY_POWER (116) / KEY_SLEEP (142)
                default_evdev_codes: vec![152, 116, 142],
                group: "bottom".into(),
            },
            ButtonDef {
                id: "input".into(),
                label: "信号源".into(),
                short_label: "信号源".into(),
                // G9N9N BLE HID Consumer usage 0x0189 -> Linux KEY_DATABASE (426);
                // compatible remotes may emit KEY_TV (377), KEY_PVR (366), KEY_VIDEO (393), KEY_MEDIA (226)
                default_evdev_codes: vec![426, 377, 366, 393, 226],
                group: "bottom".into(),
            },
            ButtonDef {
                id: "vol_up".into(),
                label: "音量 +".into(),
                short_label: "音量+".into(),
                default_evdev_codes: vec![115], // KEY_VOLUMEUP
                group: "side".into(),
            },
            ButtonDef {
                id: "vol_down".into(),
                label: "音量 -".into(),
                short_label: "音量-".into(),
                default_evdev_codes: vec![114], // KEY_VOLUMEDOWN
                group: "side".into(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_g9n9n_model_has_all_15_logical_buttons() {
        let model = active_remote_model();
        assert_eq!(model.id(), "google-g9n9n");
        assert_eq!(model.vendor_product(), Some((0x18d1, 0x9450)));
        let buttons = model.buttons();
        assert_eq!(buttons.len(), 15);
        assert_eq!(buttons.iter().filter(|b| b.group == "side").count(), 2);
        let map = model.default_code_map();
        assert_eq!(map.get(&115).map(String::as_str), Some("vol_up"));
        assert_eq!(map.get(&114).map(String::as_str), Some("vol_down"));
        assert_eq!(map.get(&583).map(String::as_str), Some("voice"));
        assert_eq!(map.get(&152).map(String::as_str), Some("power"));
        assert_eq!(map.get(&116).map(String::as_str), Some("power"));
        assert_eq!(map.get(&142).map(String::as_str), Some("power"));
        assert_eq!(map.get(&426).map(String::as_str), Some("input"));
        assert_eq!(map.get(&377).map(String::as_str), Some("input"));
    }
}
