//! Edge-triggered Win32 `GetAsyncKeyState` hotkey poller active strictly while
//! at least one game session is running.
//!
//! Avoids `WH_KEYBOARD_LL` global hooks (anti-cheat safe), distinguishes
//! `Shift_L`/`Shift_R` (`VK_LSHIFT`/`VK_RSHIFT`), never swallows keys from the
//! game, and works inside exclusive fullscreen / Raw Input titles.

#![cfg_attr(windows, expect(unsafe_code, reason = "Win32 GetAsyncKeyState FFI"))]

use irori_runtime::hud::keysym::{Win32KeyCombo, keysym_combo_to_win32};

/// Actions triggered by in-game RTSS HUD hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtssHotkeyAction {
    ToggleHud,
    CyclePreset,
    ToggleLogging,
}

/// Active keybindings tracked by the poller.
#[derive(Debug, Clone, Default)]
pub struct RtssHotkeyBindings {
    pub toggle_hud: Option<Win32KeyCombo>,
    pub cycle_preset: Option<Win32KeyCombo>,
    pub toggle_logging: Option<Win32KeyCombo>,
}

impl RtssHotkeyBindings {
    /// Parse string combos from a [`irori_settings_schema::MangoHudProfile`].
    pub fn from_strings(
        toggle_hud: &str,
        cycle_preset: &str,
        toggle_logging: &str,
        logging_enabled: bool,
    ) -> Self {
        Self {
            toggle_hud: keysym_combo_to_win32(toggle_hud),
            cycle_preset: keysym_combo_to_win32(cycle_preset),
            toggle_logging: logging_enabled
                .then(|| keysym_combo_to_win32(toggle_logging))
                .flatten(),
        }
    }
}

/// Edge-detector keeping previous press states so holding a combo fires once.
#[derive(Debug, Default)]
pub struct HotkeyEdgeTracker {
    prev_hud: bool,
    prev_preset: bool,
    prev_logging: bool,
}

impl HotkeyEdgeTracker {
    /// Poll `bindings` against `is_down(vk)` and return any newly triggered actions.
    pub fn poll_with(
        &mut self,
        bindings: &RtssHotkeyBindings,
        mut is_down: impl FnMut(u16) -> bool,
    ) -> Vec<RtssHotkeyAction> {
        let mut fired = Vec::new();
        let hud_now = bindings
            .toggle_hud
            .as_ref()
            .is_some_and(|c| combo_down(c, &mut is_down));
        let preset_now = bindings
            .cycle_preset
            .as_ref()
            .is_some_and(|c| combo_down(c, &mut is_down));
        let log_now = bindings
            .toggle_logging
            .as_ref()
            .is_some_and(|c| combo_down(c, &mut is_down));

        if hud_now && !self.prev_hud {
            fired.push(RtssHotkeyAction::ToggleHud);
        }
        if preset_now && !self.prev_preset {
            fired.push(RtssHotkeyAction::CyclePreset);
        }
        if log_now && !self.prev_logging {
            fired.push(RtssHotkeyAction::ToggleLogging);
        }

        self.prev_hud = hud_now;
        self.prev_preset = preset_now;
        self.prev_logging = log_now;
        fired
    }

    /// Poll live Win32 keyboard state via `GetAsyncKeyState`.
    #[cfg(target_os = "windows")]
    pub fn poll_os(&mut self, bindings: &RtssHotkeyBindings) -> Vec<RtssHotkeyAction> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        self.poll_with(bindings, |vk| {
            // SAFETY: `GetAsyncKeyState` is a stateless Win32 query taking a VK code.
            (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000) != 0
        })
    }

    #[cfg(not(target_os = "windows"))]
    pub fn poll_os(&mut self, _bindings: &RtssHotkeyBindings) -> Vec<RtssHotkeyAction> {
        Vec::new()
    }
}

fn combo_down(combo: &Win32KeyCombo, is_down: &mut impl FnMut(u16) -> bool) -> bool {
    if !is_down(combo.key_vk) {
        return false;
    }
    combo.modifier_vks.iter().all(|&m| is_down(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_only_on_rising_edge_and_distinguishes_modifier_side() {
        let bindings =
            RtssHotkeyBindings::from_strings("Shift_R+F12", "Shift_R+F10", "Shift_L+F2", true);
        let mut tracker = HotkeyEdgeTracker::default();

        // Left Shift + F12 must NOT trigger Shift_R+F12.
        assert!(
            tracker
                .poll_with(&bindings, |vk| vk == 0xA0 || vk == 0x7B)
                .is_empty()
        );
        // Right Shift + F12 fires once on press, not while held.
        assert_eq!(
            tracker.poll_with(&bindings, |vk| vk == 0xA1 || vk == 0x7B),
            vec![RtssHotkeyAction::ToggleHud]
        );
        assert!(
            tracker
                .poll_with(&bindings, |vk| vk == 0xA1 || vk == 0x7B)
                .is_empty()
        );
        // Release and press again fires once more.
        assert!(tracker.poll_with(&bindings, |_| false).is_empty());
        assert_eq!(
            tracker.poll_with(&bindings, |vk| vk == 0xA1 || vk == 0x7B),
            vec![RtssHotkeyAction::ToggleHud]
        );
    }
}
