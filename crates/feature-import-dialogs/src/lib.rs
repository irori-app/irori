//! Sideload, Lutris script installer, metadata fetch, and online art picker
//! dialogs extracted from `irori-library`.
//!
//! # Wiring (shell)
//!
//! 1. Call [`init`] once at startup to register `library.` translations and
//!    bind `ART_PICKER_CONTEXT` keyboard navigation actions.
//! 2. Install [`open_art_picker_dialog`] via `irori_ui::art_picker::install`
//!    and the cross-feature hooks via `irori_ui::import_dialogs::install`.

mod dialogs;
pub mod heroic_import;
mod i18n;
#[cfg(test)]
mod pass2_ui_tests;
#[cfg(test)]
mod test_ports;
#[cfg(test)]
mod ui_tests;

use std::sync::Arc;

use gpui_kit::{AnyView, App, AppContext as _, Global, KeyBinding, SharedString, Window};
use irori_ui::import_dialogs::{
    ArtPickerDoneFn, ArtPickerRequest, ExistingMetadata, FetcherMode, MetadataFetchDoneFn,
    MetadataFetchOutcome,
};
use irori_ui::store_ports::emulation::EmulationPort;
use irori_ui::store_ports::sideload::SideloadPort;

pub use dialogs::folder::{
    open_add_dropped_files_dialog, open_add_dropped_folder_dialog, open_add_folder_dialog,
    open_platform_folder, open_rom_folder_dialog,
};
pub use dialogs::lutris::open_lutris_installer;
pub use dialogs::metadata_fetch::open_metadata_fetch_dialog;
pub use dialogs::sideload::{
    open_add_dropped_file_dialog, open_add_emulated_game_dialog, open_add_game_dialog,
    open_add_game_in_prefix_dialog, open_edit_app_dialog, open_play_as_pc_game_dialog,
    open_sideload_dialog_for_path,
};
pub use dialogs::steamgrid::{ART_PICKER_CONTEXT, open_art_picker_dialog};

gpui_kit::actions!(
    import_dialogs,
    [
        ArtPickerUp,
        ArtPickerDown,
        ArtPickerLeft,
        ArtPickerRight,
        UseArt,
        SearchArt,
        PrevArtSource,
        NextArtSource,
    ]
);

struct KeysBound;
impl Global for KeysBound {}

/// Register `library.` translations and bind `ART_PICKER_CONTEXT` keys.
pub fn init(cx: &mut App) {
    i18n::register();
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    let art = Some(ART_PICKER_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", ArtPickerUp, art),
        KeyBinding::new("down", ArtPickerDown, art),
        KeyBinding::new("left", ArtPickerLeft, art),
        KeyBinding::new("right", ArtPickerRight, art),
        KeyBinding::new("enter", UseArt, art),
        KeyBinding::new("ctrl-enter", SearchArt, art),
        KeyBinding::new("ctrl-f", SearchArt, art),
        KeyBinding::new("pageup", PrevArtSource, art),
        KeyBinding::new("pagedown", NextArtSource, art),
    ]);
}

pub(crate) fn sideload_store(cx: &App) -> Option<Arc<dyn SideloadPort>> {
    irori_ui::store_ports::sideload_port(cx)
}

pub(crate) fn emulation_store(cx: &App) -> Option<Arc<dyn EmulationPort>> {
    irori_ui::store_ports::emulation_port(cx)
}

#[cfg(test)]
pub(crate) fn install_sideload_store(store: Arc<dyn SideloadPort>, cx: &mut App) {
    irori_ui::store_ports::install_sideload_port(Some(store), cx);
}

#[cfg(test)]
pub(crate) fn install_emulation_store(store: Arc<dyn EmulationPort>, cx: &mut App) {
    irori_ui::store_ports::install_emulation_port(Some(store), cx);
}

/// Build an embedded `ArtPicker` view and invoke `on_done` when a URL is picked or cancelled.
pub fn embed_art_picker_view(
    req: ArtPickerRequest,
    on_done: ArtPickerDoneFn,
    window: &mut Window,
    cx: &mut App,
) -> (SharedString, AnyView) {
    use dialogs::steamgrid::{ArtPicker, ArtPickerEvent};
    let title = dialogs::steamgrid::art_kind_title(req.kind);
    let picker = cx.new(|cx| {
        let mut p = match req.game_id.as_ref() {
            Some(id) => ArtPicker::for_game(req.kind, Some(id), &req.query, window, cx),
            None => ArtPicker::for_sideload(req.kind, &req.query, window, cx),
        };
        if let Some(src) = req.initial_source {
            p.set_source(src, cx);
        }
        p
    });
    picker.update(cx, |p, cx| p.focus(window, cx));
    let win_handle = window.window_handle();
    cx.subscribe(&picker, move |_, event: &ArtPickerEvent, cx| {
        let picked = match event {
            ArtPickerEvent::Picked(url) => Some(url.clone()),
            ArtPickerEvent::Cancelled => None,
        };
        if let Err(e) = win_handle.update(cx, |_, window, cx| on_done(picked, window, cx)) {
            tracing::debug!("art picker host window closed: {e:#}");
        }
    })
    .detach();
    (title, picker.into())
}

/// Build an embedded `MetadataFetcher` view and invoke `on_done` when applied or cancelled.
pub fn embed_metadata_fetcher_view(
    mode: FetcherMode,
    query: String,
    existing: ExistingMetadata,
    on_done: MetadataFetchDoneFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    use dialogs::metadata_fetch::{MetadataFetchEvent, MetadataFetcher};
    let fetcher = cx.new(|cx| MetadataFetcher::new(mode, &query, existing, window, cx));
    fetcher.update(cx, |f, cx| f.focus(window, cx));
    let win_handle = window.window_handle();
    cx.subscribe(&fetcher, move |_, event: &MetadataFetchEvent, cx| {
        let outcome = match event {
            MetadataFetchEvent::Applied(data) => MetadataFetchOutcome::Applied(data.clone()),
            MetadataFetchEvent::SearchWeb(q) => MetadataFetchOutcome::SearchWeb(q.clone()),
            MetadataFetchEvent::Cancelled => MetadataFetchOutcome::Cancelled,
        };
        if let Err(e) = win_handle.update(cx, |_, window, cx| on_done(outcome, window, cx)) {
            tracing::debug!("metadata fetcher host window closed: {e:#}");
        }
    })
    .detach();
    fetcher.into()
}
