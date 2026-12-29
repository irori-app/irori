//! Shared GPUI reactive bridge for `irori-gamepad`.
//!
//! Exposes GPUI actions (`Up`, `Down`, `Confirm`, `Back`, ...), the reactive
//! [`GamepadModel`], button capture guards (`capture`), and telemetry/rumble
//! controls so both `irori-settings` and `irori-bigpicture` share controller
//! state without cross-feature dependencies.

pub mod capture;
pub mod text_entry;

use std::sync::Arc;
use std::time::Instant;

use futures::channel::mpsc::UnboundedSender;
use gpui_kit::{Action, AnyWindowHandle, App, Entity, Global, actions};
pub use irori_gamepad::*;

pub use capture::{ButtonCapture, capture_buttons, capture_buttons_raw, is_capturing};

actions!(
    irori_gamepad,
    [
        /// Move up (D-pad, left stick, or the Up arrow in Big Picture).
        Up,
        /// Move down.
        Down,
        /// Move left.
        Left,
        /// Move right.
        Right,
        /// Activate the focused item (A / Cross).
        Confirm,
        /// Close the topmost layer or go back (B / Circle).
        Back,
        /// Secondary action of the focused item, e.g. play directly (X / Square).
        Alt,
        /// Open library search (Y / Triangle) or type Space in the OSK.
        Search,
        /// Open the context or quick menu (Start / Options / +).
        Menu,
        /// Previous page (LB / L1).
        PrevPage,
        /// Next page (RB / R1).
        NextPage,
        /// Previous shelf or collection (LT / L2 / ZL).
        PrevTrigger,
        /// Next shelf or collection (RT / R2 / ZR).
        NextTrigger,
        /// Guide / PS / Home button.
        Guide,
        /// Resume the minimized running game from Big Picture (`Select + Start`).
        ResumeRunningGame
    ]
);

/// A button being held to open Big Picture: since when, and for how long
/// it must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldHint {
    pub since: Instant,
    pub duration: std::time::Duration,
}

/// Observable controller state: connected devices and the family of the
/// controller used last (for button glyphs). Owned by the gamepad global.
#[derive(Default)]
pub struct GamepadModel {
    controllers: Vec<ControllerInfo>,
    last_kind: Option<ControllerKind>,
    hold: Option<HoldHint>,
    telemetry: LivePadSnapshot,
}

impl GamepadModel {
    pub fn controllers(&self) -> &[ControllerInfo] {
        &self.controllers
    }

    /// Whether any controller is connected.
    pub fn is_connected(&self) -> bool {
        !self.controllers.is_empty()
    }

    /// Family of the controller used most recently, else of the first
    /// connected one; `None` without controllers.
    pub fn active_kind(&self) -> Option<ControllerKind> {
        if self.controllers.is_empty() {
            return None;
        }
        let kind = self
            .last_kind
            .or_else(|| self.controllers.first().map(|c| c.kind))?;
        Some(bindings::current().display_kind(kind))
    }

    /// The hold under way that opens Big Picture, for its hint.
    pub fn hold(&self) -> Option<HoldHint> {
        self.hold
    }

    /// Latest live stick, trigger, button, and polling-rate snapshot (updated
    /// while a [`TelemetryGuard`] is held).
    pub fn telemetry(&self) -> &LivePadSnapshot {
        &self.telemetry
    }

    /// The controller to show in status indicators.
    pub fn primary(&self) -> Option<&ControllerInfo> {
        let kind = self.active_kind()?;
        self.controllers
            .iter()
            .find(|c| c.kind == kind)
            .or_else(|| self.controllers.first())
    }

    /// Replace the connected controller list, returning whether anything changed.
    pub fn set_controllers(&mut self, list: Vec<ControllerInfo>) -> bool {
        if self.controllers == list {
            return false;
        }
        if let Some(last) = self.last_kind
            && !list.iter().any(|c| c.kind == last)
        {
            self.last_kind = None;
        }
        self.controllers = list;
        true
    }

    /// Update the most recently active controller family.
    pub fn set_last_kind(&mut self, kind: ControllerKind) -> bool {
        if self.last_kind == Some(kind) {
            return false;
        }
        self.last_kind = Some(kind);
        true
    }

    /// Update the hold-to-open-Big-Picture progress hint.
    pub fn set_hold(&mut self, hold: Option<HoldHint>) -> bool {
        if self.hold == hold {
            return false;
        }
        self.hold = hold;
        true
    }

    /// Update the latest 60 Hz telemetry snapshot.
    pub fn set_telemetry(&mut self, snapshot: LivePadSnapshot) {
        self.telemetry = snapshot;
    }
}

/// Callback installed by `irori-bigpicture` to route non-captured gamepad inputs.
pub type InputDispatcher = Arc<dyn Fn(GamepadInput, &mut App) + Send + Sync>;

struct GamepadGlobal {
    model: Entity<GamepadModel>,
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    router: Arc<InGameInputRouter>,
    dispatcher: Option<InputDispatcher>,
}

impl Global for GamepadGlobal {}

/// Whether the shared gamepad global has already been installed.
pub fn is_installed(cx: &App) -> bool {
    cx.has_global::<GamepadGlobal>()
}

/// Install the shared gamepad global (called once by `irori-bigpicture`).
pub fn install_global(
    model: Entity<GamepadModel>,
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    dispatcher: Option<InputDispatcher>,
    cx: &mut App,
) {
    let router = InGameInputRouter::new(Arc::clone(&shared), tx.clone());
    irori_gamepad::set_input_router(Arc::clone(&router));
    cx.set_global(GamepadGlobal {
        model,
        shared,
        tx,
        router,
        dispatcher,
    });
}

/// The controller model, if gamepad support has been installed.
pub fn model(cx: &App) -> Option<Entity<GamepadModel>> {
    cx.try_global::<GamepadGlobal>().map(|g| g.model.clone())
}

/// Shared reader configuration, if installed.
pub fn shared_config(cx: &App) -> Option<Arc<SharedConfig>> {
    cx.try_global::<GamepadGlobal>().map(|g| g.shared.clone())
}

/// Reader message sender (used by the Linux evdev grab thread while the overlay is open).
pub fn message_sender(cx: &App) -> Option<UnboundedSender<Message>> {
    cx.try_global::<GamepadGlobal>().map(|g| g.tx.clone())
}

/// Shared single-owner in-game input router (`EVIOCGRAB` coordinator).
pub fn input_router(cx: &App) -> Option<Arc<InGameInputRouter>> {
    cx.try_global::<GamepadGlobal>()
        .map(|g| Arc::clone(&g.router))
}

/// Enable live 60Hz stick, trigger, button, and polling-rate telemetry until
/// the returned [`TelemetryGuard`] is dropped.
pub fn start_telemetry(cx: &App) -> Option<TelemetryGuard> {
    cx.try_global::<GamepadGlobal>()
        .map(|g| g.shared.telemetry.acquire())
}

/// Trigger a non-blocking one-shot vibration pulse on the active controller.
pub fn trigger_rumble(cmd: RumbleCommand, cx: &App) {
    if let Some(global) = cx.try_global::<GamepadGlobal>() {
        global.shared.telemetry.queue_rumble(cmd);
    }
}

/// Clear accumulated high-rate stick circularity peaks in the reader thread.
/// Returns the new monotonic reset epoch so the UI can ignore any stale
/// in-flight snapshots from before the reset.
pub fn reset_telemetry(cx: &App) -> u64 {
    cx.try_global::<GamepadGlobal>()
        .map_or(0, |g| g.shared.telemetry.request_reset())
}

/// Deliver a physical controller button press (used by the reader loop and
/// offline UI tests). Returns `true` when an active [`ButtonCapture`] consumed
/// the press.
pub fn dispatch_raw_button(button: PadButton, kind: ControllerKind, cx: &mut App) -> bool {
    dispatch_raw_button_for(button, kind, PadIdentity::default(), cx)
}

/// The GPUI action dispatched for a normalized [`GamepadInput`].
pub fn action_for(input: GamepadInput) -> Box<dyn Action> {
    match input {
        GamepadInput::Up => Box::new(Up),
        GamepadInput::Down => Box::new(Down),
        GamepadInput::Left => Box::new(Left),
        GamepadInput::Right => Box::new(Right),
        GamepadInput::Confirm => Box::new(Confirm),
        GamepadInput::Back => Box::new(Back),
        GamepadInput::Alt => Box::new(Alt),
        GamepadInput::Search => Box::new(Search),
        GamepadInput::Menu => Box::new(Menu),
        GamepadInput::PrevPage => Box::new(PrevPage),
        GamepadInput::NextPage => Box::new(NextPage),
        GamepadInput::PrevTrigger => Box::new(PrevTrigger),
        GamepadInput::NextTrigger => Box::new(NextTrigger),
        GamepadInput::Guide => Box::new(Guide),
    }
}

fn active_window(cx: &mut App) -> Option<AnyWindowHandle> {
    if let Some(window) = cx.active_window() {
        return Some(window);
    }
    cx.windows().into_iter().find(|handle| {
        handle
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    })
}

/// Fallback routing when `irori-bigpicture` has not installed a full input
/// dispatcher (for example in standalone `irori-settings` tests): dispatches
/// the corresponding GPUI action directly to the active window when Big
/// Picture is current or desktop navigation is enabled with no game running.
fn dispatch_action_fallback(input: GamepadInput, cx: &mut App) {
    let in_desktop_mode = cx.has_global::<crate::nav::NavigatorHandle>()
        && crate::nav::navigator(cx).read(cx).current() != &crate::Route::BigPicture;
    if in_desktop_mode {
        let suppressed = cx.try_global::<crate::Models>().is_some_and(|m| {
            m.statuses.read(cx).playing().next().is_some()
                || !m.settings.read(cx).app.controller.desktop_navigation
        });
        if suppressed || input == GamepadInput::Guide {
            return;
        }
    }
    if let Some(handle) = active_window(cx) {
        let action = action_for(input);
        if let Err(e) = handle.update(cx, |_, window, cx| {
            if window.is_action_available(action.as_ref(), cx) {
                window.dispatch_action(action, cx);
            }
        }) {
            tracing::debug!("gamepad fallback dispatch skipped: {e:#}");
        }
    }
}

/// Deliver a physical controller button press for a specific [`PadIdentity`].
/// In raw capture mode (`capture_buttons_raw`), the button is delivered
/// untranslated; in calibrated capture or normal mode, per-device calibration
/// translates the physical button first.
pub fn dispatch_raw_button_for(
    button: PadButton,
    kind: ControllerKind,
    identity: PadIdentity,
    cx: &mut App,
) -> bool {
    match capture::mode(cx) {
        Some(capture::CaptureMode::Raw) => return capture::deliver(button, kind, identity, cx),
        Some(capture::CaptureMode::Calibrated) => {
            let translated = bindings::translate_physical(button, &identity);
            return capture::deliver(translated, kind, identity, cx);
        }
        None => {}
    }
    let translated = bindings::translate_physical(button, &identity);
    if let Some(input) = bindings::input(translated, kind) {
        if let Some(dispatcher) = cx
            .try_global::<GamepadGlobal>()
            .and_then(|g| g.dispatcher.clone())
        {
            dispatcher(input, cx);
        } else {
            dispatch_action_fallback(input, cx);
        }
    } else if translated == PadButton::RightStickClick
        && cx
            .try_global::<crate::Models>()
            .is_none_or(|m| m.statuses.read(cx).playing().next().is_none())
    {
        crate::ambient_media::toggle_mute(cx);
    }
    false
}
