//! Global keyboard shortcut registration for toggling noise-cleanup bypass.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// Human-readable label for the global bypass shortcut.
pub const BYPASS_SHORTCUT_LABEL: &str = "⌃⌥B";

/// Returns the platform-appropriate global bypass hotkey (`Ctrl+Option+B` on macOS,
/// `Ctrl+Alt+B` elsewhere).
pub fn bypass_hotkey() -> HotKey {
    HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyB)
}

/// Owns the registered global bypass hotkey and polls for press events.
pub struct BypassHotkey {
    manager: GlobalHotKeyManager,
    hotkey: HotKey,
}

impl BypassHotkey {
    /// Registers the global bypass shortcut on the current (main) thread.
    pub fn register() -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|err| format!("failed to initialize global hotkey manager: {err}"))?;
        let hotkey = bypass_hotkey();
        manager
            .register(hotkey)
            .map_err(|err| format!("failed to register {BYPASS_SHORTCUT_LABEL} shortcut: {err}"))?;
        Ok(Self { manager, hotkey })
    }

    /// Returns `true` if the bypass shortcut was pressed at least once since the last poll.
    ///
    /// Drains all matching press events; an odd count toggles bypass, while an even count
    /// cancels out cleanly.
    pub fn poll_toggled(&self) -> bool {
        let mut toggle = false;
        for event in GlobalHotKeyEvent::receiver().try_iter() {
            if event.id == self.hotkey.id() && event.state == HotKeyState::Pressed {
                toggle = !toggle;
            }
        }
        toggle
    }
}

impl Drop for BypassHotkey {
    fn drop(&mut self) {
        let _ = self.manager.unregister(self.hotkey);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_hotkey_uses_ctrl_alt_b_and_label() {
        let hk = bypass_hotkey();
        assert_eq!(hk.mods, Modifiers::CONTROL | Modifiers::ALT);
        assert_eq!(hk.key, Code::KeyB);
        assert_eq!(BYPASS_SHORTCUT_LABEL, "⌃⌥B");
    }
}
