//! Pure lizard-mode and desktop-profile handoff state machine.
//!
//! Guarantees that hardware lizard mode (or the user's chosen virtual trackball
//! mouse desktop profile) is restored immediately when leaving a game,
//! Alt-Tabbing to a browser, toggling via Quick Access / chord, or shutting
//! down Irori.

use serde::{Deserialize, Serialize};

use crate::profile::DesktopSwitchMode;

/// Effective operating mode of an owned Steam Controller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerMode {
    /// Firmware hardware lizard mode active (desktop mouse + clicks + scroll).
    #[default]
    HardwareLizard,
    /// Software virtual trackball mouse active while outside a game or focused
    /// on a browser/desktop window.
    DesktopVirtualMouse,
    /// Active game profile running (virtual Xbox 360 + trackpad/gyro mapping).
    InGame,
    /// In-game overlay or OSK holds an input lease; virtual outputs neutralized.
    OverlayDiverted,
}

/// Lifecycle or focus event fed into [`FocusPolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusEvent {
    GameStarted,
    GameExited,
    GameFocusLost,
    GameFocusGained,
    OverlayLeaseAcquired,
    OverlayLeaseReleased,
    UserChordToggle,
    Shutdown,
}

/// Side effects requested by a [`FocusPolicy`] state transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeTransition {
    pub previous: ControllerMode,
    pub next: ControllerMode,
    /// Send firmware feature reports to re-enable hardware lizard mode.
    pub enable_hardware_lizard: bool,
    /// Send firmware feature reports to disable hardware lizard mode.
    pub disable_hardware_lizard: bool,
    /// Neutralize all held virtual gamepad/mouse outputs immediately.
    pub neutralize_virtual_outputs: bool,
}

impl ModeTransition {
    pub fn changed(self) -> bool {
        self.previous != self.next
    }
}

/// Pure focus and mode-handoff state machine.
#[derive(Debug, Clone)]
pub struct FocusPolicy {
    desktop_mode: DesktopSwitchMode,
    mode: ControllerMode,
    game_running: bool,
    game_focused: bool,
    overlay_active: bool,
    user_forced_desktop: bool,
}

impl FocusPolicy {
    pub fn new(desktop_mode: DesktopSwitchMode) -> Self {
        let mode = match desktop_mode {
            DesktopSwitchMode::HardwareLizard => ControllerMode::HardwareLizard,
            DesktopSwitchMode::VirtualTrackballMouse => ControllerMode::DesktopVirtualMouse,
        };
        Self {
            desktop_mode,
            mode,
            game_running: false,
            game_focused: false,
            overlay_active: false,
            user_forced_desktop: false,
        }
    }

    pub fn mode(&self) -> ControllerMode {
        self.mode
    }

    pub fn desktop_mode(&self) -> DesktopSwitchMode {
        self.desktop_mode
    }

    pub fn is_game_running(&self) -> bool {
        self.game_running
    }

    /// Update the user's preferred desktop switch mode and reconcile if
    /// currently in a desktop state.
    pub fn set_desktop_mode(&mut self, next_desktop: DesktopSwitchMode) -> ModeTransition {
        self.desktop_mode = next_desktop;
        self.reconcile()
    }

    /// Apply a lifecycle, focus, overlay, or chord event and return the
    /// resulting transition actions.
    pub fn handle(&mut self, event: FocusEvent) -> ModeTransition {
        match event {
            FocusEvent::GameStarted => {
                self.game_running = true;
                self.game_focused = true;
                self.user_forced_desktop = false;
            }
            FocusEvent::GameExited => {
                self.game_running = false;
                self.game_focused = false;
                self.overlay_active = false;
                self.user_forced_desktop = false;
            }
            FocusEvent::GameFocusLost => {
                self.game_focused = false;
            }
            FocusEvent::GameFocusGained => {
                self.game_focused = true;
                self.user_forced_desktop = false;
            }
            FocusEvent::OverlayLeaseAcquired => {
                self.overlay_active = true;
            }
            FocusEvent::OverlayLeaseReleased => {
                self.overlay_active = false;
            }
            FocusEvent::UserChordToggle => {
                if self.game_running {
                    self.user_forced_desktop = !self.user_forced_desktop;
                } else {
                    // Outside a game, toggling flips between HardwareLizard and
                    // DesktopVirtualMouse.
                    self.desktop_mode = match self.desktop_mode {
                        DesktopSwitchMode::HardwareLizard => {
                            DesktopSwitchMode::VirtualTrackballMouse
                        }
                        DesktopSwitchMode::VirtualTrackballMouse => {
                            DesktopSwitchMode::HardwareLizard
                        }
                    };
                }
            }
            FocusEvent::Shutdown => {
                let prev = self.mode;
                self.game_running = false;
                self.game_focused = false;
                self.overlay_active = false;
                self.user_forced_desktop = false;
                self.mode = ControllerMode::HardwareLizard;
                return ModeTransition {
                    previous: prev,
                    next: ControllerMode::HardwareLizard,
                    enable_hardware_lizard: true,
                    disable_hardware_lizard: false,
                    neutralize_virtual_outputs: true,
                };
            }
        }
        self.reconcile()
    }

    fn desired_desktop_mode(&self) -> ControllerMode {
        match self.desktop_mode {
            DesktopSwitchMode::HardwareLizard => ControllerMode::HardwareLizard,
            DesktopSwitchMode::VirtualTrackballMouse => ControllerMode::DesktopVirtualMouse,
        }
    }

    fn reconcile(&mut self) -> ModeTransition {
        let prev = self.mode;
        let next = if self.overlay_active {
            ControllerMode::OverlayDiverted
        } else if self.game_running && self.game_focused && !self.user_forced_desktop {
            ControllerMode::InGame
        } else {
            self.desired_desktop_mode()
        };
        self.mode = next;
        ModeTransition {
            previous: prev,
            next,
            enable_hardware_lizard: prev != ControllerMode::HardwareLizard
                && next == ControllerMode::HardwareLizard,
            disable_hardware_lizard: prev == ControllerMode::HardwareLizard
                && next != ControllerMode::HardwareLizard,
            neutralize_virtual_outputs: prev != next
                && matches!(
                    prev,
                    ControllerMode::InGame | ControllerMode::DesktopVirtualMouse
                ),
        }
    }
}
