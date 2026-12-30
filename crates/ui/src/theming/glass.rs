//! Translucent window chrome ("glass") bridge backed by [`irori_ui_desktop::glass`].

use gpui_kit::App;
use irori_settings_schema::Translucency;

pub use irori_ui_desktop::glass::{
    Glass, apply, chrome, chrome_surfaces, current, over, page, refit, solid_pages,
    window_background, x11_window_id,
};

/// The glass a preference asks for on this machine, honouring the active
/// desktop's frosted-window setting when available.
pub fn resolve(pref: Translucency, cx: &App) -> Glass {
    irori_ui_desktop::glass::resolve_for(pref, crate::theme::desktop_frost(cx))
}
