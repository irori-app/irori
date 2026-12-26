#![forbid(unsafe_code)]
//! Unified Addons settings feature (`irori-extensions-ui`) combining
//! declarative Theme/Layout Packs and sandboxed Functional Extensions /
//! Custom Store Adapters.
//!
//! Public seam:
//! - [`init`] registers the scoped `settings.` translation catalogs.
//! - [`addons_view`] builds an embedded `AnyView` for `SettingsView`.
//! - [`open_addon_modal`] handles validated `irori://addon/<id>` deep links.
//! - [`open_ext_dev_modal`] handles `--ext-dev <dir>` ephemeral session consent.

pub mod addon_modal;
pub mod consent_modal;
pub mod model;
pub mod ops;
pub mod view;

use std::path::PathBuf;
use std::sync::Once;

use gpui_kit::{AnyView, App, AppContext as _, Window};

pub use addon_modal::{open_addon_modal, open_ext_dev_modal};
pub use view::AddonsView;

/// Register the `settings.` translations used by the Addons feature.
pub fn init(_cx: &mut App) {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    });
}

/// Build the embedded unified Addons view for [`irori_ui::hooks::Hooks`].
pub fn addons_view(window: &mut Window, cx: &mut App) -> AnyView {
    init(cx);
    cx.new(|cx| AddonsView::new(window, cx)).into()
}

/// Open the `irori://addon/<id>` preview/manage modal with i18n initialized.
pub fn open_addon_deep_link(addon_id: String, window: &mut Window, cx: &mut App) {
    init(cx);
    open_addon_modal(addon_id, window, cx);
}

/// Open the `--ext-dev <dir>` ephemeral session consent modal with i18n initialized.
pub fn open_dev_extension(dir: PathBuf, window: &mut Window, cx: &mut App) {
    init(cx);
    open_ext_dev_modal(dir, window, cx);
}

/// Dispatch CLI `irori://addon/<id>` and `--ext-dev <dir>` intents cleanly.
pub fn handle_cli_addons(
    addon: Option<String>,
    ext_dev: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(id) = addon {
        open_addon_deep_link(id, window, cx);
    } else if let Some(dir) = ext_dev {
        open_dev_extension(dir, window, cx);
    }
}

#[cfg(test)]
mod tests;
