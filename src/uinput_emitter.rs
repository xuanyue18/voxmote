//! `/dev/uinput` virtual keyboard and media key emitter.

use anyhow::{anyhow, Context, Result};
use evdev::uinput::{VirtualDevice, VirtualDeviceBuilder};
use evdev::{AttributeSet, EventType, InputEvent, Key};
use std::sync::Mutex;
use std::time::Duration;
use tracing::{info, warn};

use crate::config::MacroStep;
use crate::keymap::parse_shortcut;

/// Returns the set of Linux evdev keycodes registered on `VoxMote Virtual Deck`.
///
/// Includes standard keyboard, navigation, modifier, media, and Android TV keys so
/// `udev` (`input_id`) marks `ID_INPUT_KEYBOARD=1` and `libinput` / `Niri` treats the
/// virtual device as a full keyboard, while skipping `KEY_RFKILL` (247) so the kernel
/// does not attach an unrelated `rfkill` handler.
pub fn virtual_keyboard_keycodes() -> Vec<u16> {
    let mut codes = Vec::with_capacity(260);
    for code in 1u16..=248 {
        if code == 247 {
            // Skip KEY_RFKILL to avoid attaching kernel rfkill handler
            continue;
        }
        codes.push(code);
    }
    codes.extend_from_slice(&[352, 353, 366, 377, 582, 583]);
    codes
}

pub struct UinputEmitter {
    device: Mutex<Option<VirtualDevice>>,
}

impl UinputEmitter {
    pub fn new() -> Self {
        let dev = match create_virtual_keyboard() {
            Ok(d) => {
                info!("已创建 /dev/uinput 虚拟键盘设备 (VoxMote Virtual Deck)");
                Some(d)
            }
            Err(e) => {
                warn!("暂无法创建 /dev/uinput 虚拟设备（将在需要时重试）: {e:#}");
                None
            }
        };
        Self {
            device: Mutex::new(dev),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.device.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Ensure the `/dev/uinput` virtual keyboard exists, lazily creating it if needed.
    /// Returns `Ok(true)` if the virtual device was freshly created on this call, or `Ok(false)`
    /// if it was already ready.
    pub fn ensure_ready(&self) -> Result<bool> {
        let mut guard = self
            .device
            .lock()
            .map_err(|_| anyhow!("uinput 锁已损坏"))?;
        if guard.is_some() {
            return Ok(false);
        }
        let dev = create_virtual_keyboard()?;
        info!("已恢复创建 /dev/uinput 虚拟键盘设备 (VoxMote Virtual Deck)");
        *guard = Some(dev);
        Ok(true)
    }

    /// Emit a single batch of events. Note: `evdev::uinput::VirtualDevice::emit()`
    /// automatically appends `EV_SYN / SYN_REPORT`, so callers must NOT append a
    /// duplicate `SYN_REPORT`.
    fn emit_events(&self, events: &[InputEvent]) -> Result<()> {
        let mut guard = self
            .device
            .lock()
            .map_err(|_| anyhow!("uinput 锁已损坏"))?;
        if guard.is_none() {
            *guard = Some(create_virtual_keyboard()?);
            info!("已按需重建 /dev/uinput 虚拟键盘设备 (VoxMote Virtual Deck)");
        }
        let dev = guard.as_mut().unwrap();
        if let Err(e) = dev.emit(events) {
            *guard = None;
            return Err(anyhow!("发送 uinput 事件失败: {e}"));
        }
        Ok(())
    }

    /// Emit a single key press (`value = 1`) or release (`value = 0`) followed by one `SYN_REPORT`.
    pub fn emit_key(&self, code: u16, value: i32) -> Result<()> {
        let ev = [InputEvent::new(EventType::KEY, code, value)];
        self.emit_events(&ev)
    }

    /// Press down all keys in `codes` synchronously in order (each with its own `SYN_REPORT`).
    #[allow(dead_code)]
    pub fn press_combo(&self, codes: &[u16]) -> Result<()> {
        for &c in codes {
            self.emit_key(c, 1)?;
        }
        Ok(())
    }

    /// Release all keys in `codes` synchronously in reverse order (each with its own `SYN_REPORT`).
    pub fn release_combo(&self, codes: &[u16]) -> Result<()> {
        for &c in codes.iter().rev() {
            self.emit_key(c, 0)?;
        }
        Ok(())
    }

    /// Press down all keys in `codes` sequentially with a small stagger between keys so
    /// Wayland compositors (Niri) and IME grabs (`fcitx5-wetypex` `Control+Super_L`)
    /// observe each modifier state update before the next key arrives.
    pub async fn press_combo_seq(&self, codes: &[u16]) -> Result<()> {
        if self.ensure_ready()? {
            // Brief settle so libinput / Niri attaches the freshly created uinput device
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
        for (idx, &c) in codes.iter().enumerate() {
            self.emit_key(c, 1)?;
            if idx + 1 < codes.len() {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
        Ok(())
    }

    /// Release all keys in `codes` sequentially in reverse order with a small stagger.
    pub async fn release_combo_seq(&self, codes: &[u16]) -> Result<()> {
        for (idx, &c) in codes.iter().rev().enumerate() {
            self.emit_key(c, 0)?;
            if idx + 1 < codes.len() {
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
        }
        Ok(())
    }

    /// Press and release a shortcut expression like `"Ctrl+Shift+V"`.
    pub async fn tap_shortcut(&self, expr: &str) -> Result<()> {
        let codes = parse_shortcut(expr).map_err(|e| anyhow!(e))?;
        self.tap_codes(&codes).await
    }

    /// Press and release keycodes sequentially with reliable timing for Wayland/Niri/Fcitx5.
    pub async fn tap_codes(&self, codes: &[u16]) -> Result<()> {
        if codes.is_empty() {
            return Ok(());
        }
        if self.ensure_ready()? {
            // Brief settle so libinput / Niri attaches the freshly created uinput device
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
        if codes.len() == 1 {
            self.emit_key(codes[0], 1)?;
            tokio::time::sleep(Duration::from_millis(24)).await;
            self.emit_key(codes[0], 0)?;
            return Ok(());
        }
        // Stagger modifiers one by one, then press main key, hold briefly, then release in reverse
        self.press_combo_seq(codes).await?;
        tokio::time::sleep(Duration::from_millis(28)).await;
        self.release_combo_seq(codes).await?;
        Ok(())
    }

    pub async fn execute_macro(&self, steps: &[MacroStep]) -> Result<()> {
        for step in steps {
            match step {
                MacroStep::Shortcut { keys } => {
                    self.tap_shortcut(keys).await?;
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
                MacroStep::Delay { ms } => {
                    tokio::time::sleep(Duration::from_millis((*ms).min(5000))).await;
                }
            }
        }
        Ok(())
    }
}

fn create_virtual_keyboard() -> Result<VirtualDevice> {
    let mut keys = AttributeSet::<Key>::new();
    for code in virtual_keyboard_keycodes() {
        keys.insert(Key::new(code));
    }

    let device = VirtualDeviceBuilder::new()
        .context("打开 /dev/uinput 失败，请检查读写权限")?
        .name("VoxMote Virtual Deck")
        .with_keys(&keys)
        .context("配置 uinput 按键集合失败")?
        .build()
        .context("创建 uinput 虚拟设备失败")?;

    Ok(device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_virtual_keyboard_keycodes_satisfy_libinput_and_skip_rfkill() {
        let codes = virtual_keyboard_keycodes();
        // Must include standard keyboard keys (ESC..Z, Enter, Space, Modifiers, Arrows, Volume)
        for required in [1u16, 15, 28, 29, 30, 42, 56, 57, 103, 105, 106, 108, 113, 114, 115, 125] {
            assert!(codes.contains(&required), "missing keycode {required}");
        }
        // Must skip KEY_RFKILL (247) so kernel does not attach rfkill handler
        assert!(!codes.contains(&247));
    }
}
