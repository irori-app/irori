//! Platforms without an interactive drawer use the existing Big Picture route.

use gpui_kit::App;
use irori_core::GameId;

use crate::gamepad::GamepadInput;

pub(crate) fn is_open(_cx: &App) -> bool {
    false
}

pub(crate) fn window_handle(_cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
    None
}

pub(crate) fn refresh_if_open(_cx: &mut App) {}

pub(crate) fn close(_cx: &mut App) {}

pub(crate) fn dispatch_input(_input: GamepadInput, _cx: &mut App) -> bool {
    false
}

pub(crate) fn toggle_or_try_open(_game: GameId, _cx: &mut App) -> bool {
    false
}
