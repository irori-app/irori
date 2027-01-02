#![forbid(unsafe_code)]
//! Unified Addons settings feature (`irori-extensions-ui`) combining
//! declarative Theme/Layout Packs and sandboxed Functional Extensions /
//! Custom Store Adapters.
//!
//! Public seam:
//! - [`init`] registers the scoped `game.`, `settings.`, `manage.`, `shell.`, and
//!   `bigpicture.` translation catalogs.
//! - [`addons_view`] builds an embedded `AnyView` for `SettingsView`.
//! - [`hooks`] builds the [`irori_ui::hooks::AddonsHooks`] bundle installed by
//!   `crates/irori`.
//! - [`open_addon_modal`] handles validated `irori://addon/<id>` deep links.
//! - [`open_ext_dev_modal`] handles `--ext-dev <dir>` ephemeral session consent.

pub mod addon_modal;
mod author_options;
pub mod catalog;
pub mod consent_modal;
mod dev_extension;
mod dev_watch;
pub use dev_watch::watch_pack_edits;
pub mod diagnostics;
pub mod ext_collections;
mod i18n;
mod local_import;
pub mod model;
pub mod ops;
mod scene_controls;
pub mod slot_host;
pub mod slots_prefs;
pub mod state;
pub mod trial_bar;
pub mod view;

mod help;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyView, App, Window};
use irori_ui::hooks::{AddonsHooks, PackApplyCallbacks};

pub use addon_modal::{open_addon_modal, open_ext_dev_modal};
pub use i18n::CATALOGS;
pub use view::AddonsView;

/// Register the co-located Addons translations and shared core catalogs.
pub fn init(cx: &mut App) {
    i18n::register();
    irori_ui::theme_registry::register::<model::AddonsTab>(cx);
}

/// Wire live extension host callbacks (`settings_resolver`) onto `ext_host`.
pub fn bind_host_capabilities(ext_host: &Arc<irori_extensions::ExtHostManager>) {
    if let Some(caps) = ext_host.host_capabilities() {
        let host = Arc::clone(ext_host);
        caps.set_settings_resolver(Arc::new(move |ext_id| {
            let key = irori_extensions::WorkerKey::default_slot(ext_id);
            let Some(m) = host.registered_manifest(&key) else {
                return Default::default();
            };
            m.options
                .as_deref()
                .and_then(|s| host.load_options(&m).ok().map(|sel| sel.values(s)))
                .unwrap_or_default()
        }));
    }
}

/// Build the [`AddonsHooks`] bundle wired into [`irori_ui::hooks::Hooks`] by
/// `crates/irori`.
pub fn hooks(pack_apply: PackApplyCallbacks) -> AddonsHooks {
    let apply_for_settings = pack_apply.clone();
    let apply_for_manage = pack_apply.clone();
    let apply_for_trial = pack_apply.clone();
    let apply_for_bp = pack_apply.clone();

    AddonsHooks {
        packs_settings_panel: Some(Arc::new(move |window, cx| {
            init(cx);
            slots_prefs::packs_settings_panel_view(apply_for_settings.clone(), window, cx)
        })),
        extensions_manage_tab: Some(Arc::new(move |window, cx| {
            init(cx);
            catalog::extensions_manage_tab_handle(apply_for_manage.clone(), window, cx)
        })),
        trial_bar_view: Some(Arc::new(move |window, cx| {
            init(cx);
            trial_bar::trial_bar_view(apply_for_trial.clone(), window, cx)
        })),
        card: Some(irori_ui_widgets::cards::live),
        named_card: Some(irori_ui_widgets::cards::named),
        region_strip: Some(irori_ui_widgets::widgets::library::strip),
        region_feature: Some(irori_ui_widgets::widgets::library::feature),
        game_image: Some(irori_ui_widgets::widgets::images::render),
        library_shelf: Some(irori_ui_widgets::widgets::library_shelf),
        widget_panel: Some(irori_ui_widgets::widgets::render),
        named_slot: Some(slot_host::named_slot),
        studio_mixer: Some(slots_prefs::studio_mix),
        headlines: None,
        orbit: Some(irori_ui_widgets::orbit::render),
        named_badge: Some(slot_host::named_badge),
        game_card_badges: Some(Arc::new(slot_host::game_card_badges)),
        sidebar_pages: Some(Arc::new(slot_host::sidebar_pages)),
        bp_extension_shelves: Some(Arc::new(slot_host::bp_extension_shelves)),
        customize_pack: Some(author_options::pack),
        bp_packs_panel: Some(Arc::new(move |window, cx| {
            init(cx);
            slots_prefs::bp_packs_panel_view(apply_for_bp.clone(), window, cx)
        })),
        ensure_ext_collections: Some(Arc::new(ext_collections::ensure)),
        ext_collections_with_rev: Some(Arc::new(ext_collections::current_with_rev)),
        pack_apply,
    }
}

/// Build the embedded unified Addons view for [`irori_ui::hooks::Hooks`].
pub fn addons_view(window: &mut Window, cx: &mut App) -> AnyView {
    init(cx);
    catalog::extensions_manage_tab_handle(
        irori_ui::hooks::addons::pack_apply_callbacks(cx),
        window,
        cx,
    )
    .view
}

/// Open the `irori://addon/<id>` preview/manage modal with i18n initialized.
pub fn open_addon_deep_link(addon_id: String, window: &mut Window, cx: &mut App) {
    init(cx);
    addon_modal::open_details(addon_id, window, cx);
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

/// Drop discardable 1.7.0 extension caches (idle community catalog snapshot and
/// declarative UI slot cache) without interrupting active Quick Peek or Trial sessions.
pub fn clear_volatile_caches(cx: &mut App) {
    trial_bar::clear_idle_catalog_cache(cx);
    slot_host::clear_slot_cache(cx);
}

#[cfg(test)]
mod tests;
