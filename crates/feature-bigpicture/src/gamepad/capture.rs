//! Raw physical controller button capture for remapping.
//!
//! While a [`ButtonCapture`] guard is alive, the gamepad reader emits raw
//! [`PadButton`] presses instead of routing navigation actions, chords, or
//! Big Picture holds. Dropping the guard always releases suppression without
//! needing `&mut App`, so capture can never get stuck on error, view close,
//! or panic.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use gpui_kit::{App, Global};

use super::input::{ControllerKind, PadButton, PadIdentity};

pub(super) const CAPTURE_NONE: u8 = 0;
pub(super) const CAPTURE_CALIBRATED: u8 = 1;
pub(super) const CAPTURE_RAW: u8 = 2;

/// Whether capture receives calibrated logical buttons or untranslated raw
/// physical buttons (for the per-controller calibration wizard).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CaptureMode {
    Calibrated,
    Raw,
}

impl CaptureMode {
    fn code(self) -> u8 {
        match self {
            CaptureMode::Calibrated => CAPTURE_CALIBRATED,
            CaptureMode::Raw => CAPTURE_RAW,
        }
    }
}

type ButtonCallback = Rc<dyn Fn(PadButton, ControllerKind, PadIdentity, &mut App)>;

struct CaptureEntry {
    id: u64,
    mode: CaptureMode,
    callback: ButtonCallback,
}

pub(super) struct CaptureState {
    next_id: Cell<u64>,
    active: Arc<AtomicU8>,
    entry: RefCell<Option<CaptureEntry>>,
}

impl CaptureState {
    fn new() -> Self {
        Self {
            next_id: Cell::new(0),
            active: Arc::new(AtomicU8::new(CAPTURE_NONE)),
            entry: RefCell::new(None),
        }
    }

    pub(super) fn active_flag(&self) -> Arc<AtomicU8> {
        self.active.clone()
    }
}

struct CaptureGlobal(Rc<CaptureState>);

impl Global for CaptureGlobal {}

/// Active controller button capture handle.
///
/// While this guard is alive, controller button presses are routed to the
/// registered callback and normal controller UI navigation is suppressed.
/// Dropping the guard restores normal controller input.
pub struct ButtonCapture {
    id: u64,
    state: Rc<CaptureState>,
}

impl Drop for ButtonCapture {
    fn drop(&mut self) {
        let mut slot = self.state.entry.borrow_mut();
        if slot.as_ref().is_some_and(|entry| entry.id == self.id) {
            *slot = None;
            self.state.active.store(CAPTURE_NONE, Ordering::Release);
        }
    }
}

pub(super) fn state(cx: &mut App) -> Rc<CaptureState> {
    if let Some(global) = cx.try_global::<CaptureGlobal>() {
        return global.0.clone();
    }
    let state = Rc::new(CaptureState::new());
    cx.set_global(CaptureGlobal(state.clone()));
    state
}

fn install(cx: &mut App, mode: CaptureMode, callback: ButtonCallback) -> ButtonCapture {
    let state = state(cx);
    let id = state.next_id.get().wrapping_add(1).max(1);
    state.next_id.set(id);
    *state.entry.borrow_mut() = Some(CaptureEntry { id, mode, callback });
    state.active.store(mode.code(), Ordering::Release);
    ButtonCapture { id, state }
}

/// Begin capturing calibrated controller button presses (for job remapping).
///
/// Replaces any previous active capture listener; dropping an older
/// [`ButtonCapture`] guard afterwards will not cancel the newer capture.
pub fn capture_buttons(
    cx: &mut App,
    on_button: impl Fn(PadButton, ControllerKind, &mut App) + 'static,
) -> ButtonCapture {
    install(
        cx,
        CaptureMode::Calibrated,
        Rc::new(move |button, kind, _, cx| on_button(button, kind, cx)),
    )
}

/// Begin capturing untranslated raw physical controller button presses with
/// device identity (for the sequential controller calibration wizard).
pub fn capture_buttons_raw(
    cx: &mut App,
    on_button: impl Fn(PadButton, ControllerKind, PadIdentity, &mut App) + 'static,
) -> ButtonCapture {
    install(cx, CaptureMode::Raw, Rc::new(on_button))
}

/// Current capture mode, or `None` when not capturing.
pub(super) fn mode(cx: &App) -> Option<CaptureMode> {
    cx.try_global::<CaptureGlobal>()
        .and_then(|g| g.0.entry.borrow().as_ref().map(|e| e.mode))
}

/// Whether button capture is currently suppressing controller navigation.
pub fn is_capturing(cx: &App) -> bool {
    cx.try_global::<CaptureGlobal>()
        .is_some_and(|g| g.0.active.load(Ordering::Acquire) != CAPTURE_NONE)
}

/// Deliver a button press to the active capture callback, returning whether a
/// capture listener consumed it.
pub(super) fn deliver(
    button: PadButton,
    kind: ControllerKind,
    identity: PadIdentity,
    cx: &mut App,
) -> bool {
    // Clone the Rc and drop the RefCell borrow before invoking the callback,
    // because the callback commonly drops its ButtonCapture guard immediately.
    let callback = cx
        .try_global::<CaptureGlobal>()
        .and_then(|g| g.0.entry.borrow().as_ref().map(|e| e.callback.clone()));
    if let Some(cb) = callback {
        cb(button, kind, identity, cx);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[gpui_kit::test]
    fn guard_drop_and_replacement_keep_capture_state_consistent(cx: &mut TestAppContext) {
        let seen = Rc::new(RefCell::new(Vec::<(u8, PadButton)>::new()));
        let s1 = seen.clone();
        let g1 = cx.update(|cx| {
            assert!(!is_capturing(cx));
            capture_buttons(cx, move |button, _, _| {
                s1.borrow_mut().push((1, button));
            })
        });
        cx.update(|cx| {
            assert!(is_capturing(cx));
            assert!(deliver(
                PadButton::East,
                ControllerKind::Xbox,
                PadIdentity::default(),
                cx
            ));
        });

        // Replacing with a second guard keeps capture active even after dropping the first.
        let s2 = seen.clone();
        let g2 = cx.update(|cx| {
            capture_buttons(cx, move |button, _, _| {
                s2.borrow_mut().push((2, button));
            })
        });
        drop(g1);
        cx.update(|cx| {
            assert!(is_capturing(cx));
            assert!(deliver(
                PadButton::LeftShoulder,
                ControllerKind::Xbox,
                PadIdentity::default(),
                cx
            ));
        });

        drop(g2);
        cx.update(|cx| {
            assert!(!is_capturing(cx));
            assert!(!deliver(
                PadButton::South,
                ControllerKind::Xbox,
                PadIdentity::default(),
                cx
            ));
        });

        assert_eq!(
            *seen.borrow(),
            vec![(1, PadButton::East), (2, PadButton::LeftShoulder)]
        );
    }

    #[gpui_kit::test]
    fn dropping_guard_inside_callback_releases_without_reentrancy_panic(cx: &mut TestAppContext) {
        let holder: Rc<RefCell<Option<ButtonCapture>>> = Rc::new(RefCell::new(None));
        let holder_in_cb = holder.clone();
        let captured = Rc::new(Cell::new(None));
        let captured_in_cb = captured.clone();

        let guard = cx.update(|cx| {
            capture_buttons(cx, move |button, _, _| {
                captured_in_cb.set(Some(button));
                *holder_in_cb.borrow_mut() = None;
            })
        });
        *holder.borrow_mut() = Some(guard);

        cx.update(|cx| {
            assert!(is_capturing(cx));
            assert!(deliver(
                PadButton::RightShoulder,
                ControllerKind::Xbox,
                PadIdentity::default(),
                cx
            ));
            assert!(!is_capturing(cx));
            assert!(!deliver(
                PadButton::South,
                ControllerKind::Xbox,
                PadIdentity::default(),
                cx
            ));
        });
        assert_eq!(captured.get(), Some(PadButton::RightShoulder));
    }

    #[gpui_kit::test]
    fn capture_suppresses_navigation_until_guard_drops(cx: &mut TestAppContext) {
        use gpui_kit::{
            AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
            ParentElement as _, Render, Window, div,
        };

        struct NavCounter {
            focus: FocusHandle,
            actions: Vec<&'static str>,
        }

        impl Render for NavCounter {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &super::super::Back, _, _| {
                        this.actions.push("back");
                    }))
                    .on_action(cx.listener(|this, _: &super::super::Confirm, _, _| {
                        this.actions.push("confirm");
                    }))
                    .on_action(cx.listener(|this, _: &super::super::NextPage, _, _| {
                        this.actions.push("next_page");
                    }))
                    .child("Counter")
            }
        }

        let window = cx.add_window(|window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            NavCounter {
                focus,
                actions: Vec::new(),
            }
        });
        cx.update_window(window.into(), |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();

        let captured = Rc::new(RefCell::new(Vec::<PadButton>::new()));
        let captured_cb = captured.clone();
        let guard = cx.update(|cx| {
            capture_buttons(cx, move |button, _, _| {
                captured_cb.borrow_mut().push(button);
            })
        });

        cx.update(|cx| {
            assert!(super::super::dispatch_raw_button(
                PadButton::East,
                ControllerKind::Xbox,
                cx
            ));
            assert!(super::super::dispatch_raw_button(
                PadButton::South,
                ControllerKind::Xbox,
                cx
            ));
            assert!(super::super::dispatch_raw_button(
                PadButton::RightShoulder,
                ControllerKind::Xbox,
                cx
            ));
            // Direct dispatch_input is also suppressed while capturing.
            super::super::dispatch_input(super::super::GamepadInput::Back, cx);
        });
        cx.run_until_parked();

        assert_eq!(
            *captured.borrow(),
            vec![PadButton::East, PadButton::South, PadButton::RightShoulder]
        );
        let actions_during = window.update(cx, |v, _, _| v.actions.clone()).unwrap();
        assert!(
            actions_during.is_empty(),
            "navigation must stay suppressed during capture: {actions_during:?}"
        );

        // Dropping the guard restores normal routing immediately.
        drop(guard);
        cx.update(|cx| {
            assert!(!is_capturing(cx));
            assert!(!super::super::dispatch_raw_button(
                PadButton::East,
                ControllerKind::Xbox,
                cx
            ));
            assert!(!super::super::dispatch_raw_button(
                PadButton::South,
                ControllerKind::Xbox,
                cx
            ));
            assert!(!super::super::dispatch_raw_button(
                PadButton::RightShoulder,
                ControllerKind::Xbox,
                cx
            ));
        });
        cx.run_until_parked();

        let actions_after = window.update(cx, |v, _, _| v.actions.clone()).unwrap();
        assert_eq!(actions_after, vec!["back", "confirm", "next_page"]);
    }
}
