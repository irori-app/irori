//! Declarative pack slot preferences and installed pack panels for desktop
//! Settings and Big Picture.

use gpui_kit::{AnyView, App, Window};
use irori_ui::hooks::PackApplyCallbacks;

/// Build the Packs & Slots settings panel embedded in `Settings > Appearance`.
pub fn packs_settings_panel_view(
    _pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    crate::addons_view(window, cx)
}

/// Build the Big Picture Packs & Trial panel embedded in Big Picture settings.
pub fn bp_packs_panel_view(
    _pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    crate::addons_view(window, cx)
}
