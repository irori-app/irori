//! Window-level controller input and right-stick scroll routing.

use gpui_kit::{
    App, Entity, KeyUpEvent, Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollWheelEvent,
    TouchPhase, Window, point, px,
};
use irori_ui::Route;
use irori_ui::focus_zones::{self, Direction};
use irori_ui::gamepad::{
    ControllerKind, GamepadInput, GamepadModel, InputSource, action_for, bindings, capture,
};
use irori_ui::nav::{self, navigator};
use irori_ui_bigpicture::gamepad_ext::set_last_input_source;

use super::{active_window, game_running, hides_pointer, hint_family, pointer};

/// Whether controller navigation in desktop screens is enabled
/// (`iroriController.desktopNavigation`, defaults to `true`).
pub(super) fn desktop_navigation_enabled(cx: &App) -> bool {
    cx.try_global::<irori_ui::Models>()
        .is_none_or(|m| m.settings.read(cx).app.controller.desktop_navigation)
}

/// Whether the navigator is installed and currently on a non-Big-Picture route.
pub(super) fn in_desktop_mode(cx: &App) -> bool {
    cx.has_global::<irori_ui::nav::NavigatorHandle>()
        && navigator(cx).read(cx).current() != &Route::BigPicture
}

/// Whether `input` should activate the desktop controller hint bar right now.
pub(super) fn should_activate_hints(input: GamepadInput, cx: &mut App) -> bool {
    if crate::overlay::osk::is_open(cx) || crate::overlay::drawer::is_open(cx) {
        return true;
    }
    if in_desktop_mode(cx) {
        if game_running(cx) || active_window(cx).is_none() {
            return false;
        }
        if input == GamepadInput::Guide {
            return super::guide_opens_big_picture(cx);
        }
        return desktop_navigation_enabled(cx);
    }
    active_window(cx).is_some()
}

/// Route a right-stick scroll tick into the focused desktop window.
pub(super) fn dispatch_scroll(
    dx: f32,
    dy: f32,
    kind: ControllerKind,
    disabled: bool,
    model: &Entity<GamepadModel>,
    cx: &mut App,
) {
    if disabled
        || capture::is_capturing(cx)
        || crate::overlay::osk::is_open(cx)
        || crate::overlay::drawer::is_open(cx)
        || game_running(cx)
        || !desktop_navigation_enabled(cx)
    {
        return;
    }
    // Big Picture owns its own right-stick handling; only synthesize desktop
    // wheel events outside Big Picture (or in standalone test windows).
    if cx.has_global::<irori_ui::nav::NavigatorHandle>() && !in_desktop_mode(cx) {
        return;
    }
    let Some(handle) = active_window(cx) else {
        return;
    };
    let shown = bindings::current().display_kind(kind);
    irori_ui::controller_hint::set_active(hint_family(shown), cx);
    model.update(cx, |m, cx| {
        if m.set_last_kind(kind) {
            cx.notify();
        }
    });
    let hide = hides_pointer(cx);
    if let Err(e) = handle.update(cx, |_, window, cx| {
        pointer::mark_keyboard(window, cx);
        pointer::hide(hide, window, cx);
        scroll_in_window(dx, dy, window, cx);
    }) {
        tracing::debug!("gamepad scroll skipped: {e:#}");
    }
}

/// Synthesize a `ScrollWheelEvent` inside `window` targeted at the currently
/// focused focus zone (or the active modal's center), so right-stick scrolling
/// hits the focused scroll region even when the pointer is parked elsewhere.
pub fn scroll_in_window(dx: f32, dy: f32, window: &mut Window, cx: &mut App) {
    if dx.abs() < f32::EPSILON && dy.abs() < f32::EPSILON {
        return;
    }
    set_last_input_source(InputSource::Controller);
    let position = focus_zones::scroll_target(window, cx);
    let wheel = ScrollWheelEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    };
    window.dispatch_event(PlatformInput::ScrollWheel(wheel), cx);
}

/// Route one input inside `window`: the matching action when the focused
/// element handles it, otherwise the keyboard/focus translation.
pub fn route_in_window(input: GamepadInput, window: &mut Window, cx: &mut App) {
    set_last_input_source(InputSource::Controller);
    let action = action_for(input);
    if window.is_action_available(action.as_ref(), cx) {
        window.dispatch_action(action, cx);
        return;
    }
    let desktop = !cx.has_global::<nav::NavigatorHandle>() || in_desktop_mode(cx);
    let modal = desktop && focus_zones::has_active_modal(window, cx);
    match input {
        GamepadInput::Guide => irori_ui_bigpicture::toggle_big_picture(cx),
        GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right => {
            let (key, dir, forward) = match input {
                GamepadInput::Up => ("up", Direction::Up, false),
                GamepadInput::Down => ("down", Direction::Down, true),
                GamepadInput::Left => ("left", Direction::Left, false),
                GamepadInput::Right => ("right", Direction::Right, true),
                _ => unreachable!(),
            };
            // A row may probe Tab, restore its original stop, then propagate
            // an edge. Only a different final target counts as a handled move.
            let before = window.focused(cx);
            if !press(window, key, cx) && before == window.focused(cx) {
                if modal {
                    focus_zones::route_modal_direction(dir, window, cx);
                } else if !focus_zones::route_direction_with_layout(dir, desktop, window, cx) {
                    if forward {
                        window.focus_next(cx);
                    } else {
                        window.focus_prev(cx);
                    }
                }
            }
            if desktop
                && before != window.focused(cx)
                && (modal || focus_zones::has_zones(window, cx))
            {
                focus_zones::reveal_controller_focus(window, cx);
            }
        }
        GamepadInput::PrevPage | GamepadInput::NextPage if modal => {
            let forward = input == GamepadInput::NextPage;
            let before = window.focused(cx);
            if !press(window, if forward { "pagedown" } else { "pageup" }, cx)
                && before == window.focused(cx)
            {
                step_modal_tab(forward, window, cx);
            }
            if before != window.focused(cx) {
                focus_zones::reveal_controller_focus(window, cx);
            }
        }
        GamepadInput::Confirm => activate(window, cx),
        GamepadInput::Back => {
            if !press(window, "escape", cx) && !focus_zones::close_active_modal(window, cx) {
                nav::go_back(cx);
            }
        }
        GamepadInput::Alt => {
            press(window, "ctrl-enter", cx);
        }
        GamepadInput::Search => {
            if window.is_action_available(&focus_zones::FocusSearch, cx) {
                window.dispatch_action(Box::new(focus_zones::FocusSearch), cx);
            } else if !press(window, "ctrl-f", cx) {
                press(window, "secondary-k", cx);
            }
        }
        GamepadInput::Menu => {
            press(window, "secondary-k", cx);
        }
        GamepadInput::PrevPage => {
            if window.is_action_available(&focus_zones::PrevTab, cx) {
                window.dispatch_action(Box::new(focus_zones::PrevTab), cx);
            } else if !press(window, "pageup", cx) {
                window.focus_prev(cx);
            }
        }
        GamepadInput::NextPage => {
            if window.is_action_available(&focus_zones::NextTab, cx) {
                window.dispatch_action(Box::new(focus_zones::NextTab), cx);
            } else if !press(window, "pagedown", cx) {
                window.focus_next(cx);
            }
        }
        GamepadInput::PrevTrigger => {
            press(window, "pageup", cx);
        }
        GamepadInput::NextTrigger => {
            press(window, "pagedown", cx);
        }
    }
}

// Keep even irregular or overlapping controls reachable with the shoulders.
// Do not use window-wide Tab here. Its next stop may be behind the dialog.
fn step_modal_tab(forward: bool, window: &mut Window, cx: &mut App) {
    let Some(trap) = gpui_kit::base::active_focus_trap(window, cx) else {
        return;
    };
    let target = {
        let scoped = || {
            window
                .tab_stop_bounds()
                .filter(|(h, _)| trap.contains(h, window))
        };
        let mut stops = scoped();
        let next = if forward {
            stops
                .find(|(h, _)| h.is_focused(window))
                .and_then(|_| stops.next())
                .or_else(|| scoped().next())
        } else {
            stops
                .rfind(|(h, _)| h.is_focused(window))
                .and_then(|_| stops.next_back())
                .or_else(|| scoped().next_back())
        };
        next.map(|(handle, _)| handle.clone())
    };
    if let Some(handle) = target {
        handle.focus(window, cx);
    }
}

/// Press a key as if typed; returns whether something handled it.
fn press(window: &mut Window, key: &str, cx: &mut App) -> bool {
    match Keystroke::parse(key) {
        Ok(keystroke) => synthesize(|| window.dispatch_keystroke(keystroke, cx)),
        Err(_) => false,
    }
}

/// Run `f`, which types keys for a controller input, past the echo filter.
pub(super) fn synthesize<R>(f: impl FnOnce() -> R) -> R {
    irori_ui_bigpicture::gamepad_ext::with_synthesizing(f)
}

/// Press and release Enter, which activates the focused control (GPUI
/// clicks a focused element on the release of Enter after its press).
fn activate(window: &mut Window, cx: &mut App) {
    let Ok(keystroke) = Keystroke::parse("enter") else {
        return;
    };
    if synthesize(|| window.dispatch_keystroke(keystroke.clone(), cx)) {
        return;
    }
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
}
