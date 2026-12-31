//! Irori downloads management feature: the unified download queue, header
//! indicator pill/panel/badge, add-download dialog, and post-download power
//! actions.

mod downloads;
mod i18n;
#[cfg(test)]
mod ui_tests;

pub(crate) use irori_ui::format;
pub(crate) use irori_ui::manage_common as common;

pub use downloads::{
    DownloadCommand, DownloadsBadge, DownloadsMemory, DownloadsPanel, DownloadsPill, DownloadsView,
    any_download_busy, download_command_keywords, download_commands, keep_on,
    open_add_download_dialog, run_download_command,
};
pub use i18n::CATALOGS;

gpui_kit::actions!(
    manage,
    [
        /// Paste a link or magnet URI from the clipboard into the Add download dialog.
        PasteDownloadLink,
    ]
);

pub(crate) const DOWNLOADS_CONTEXT: &str = "Downloads";

struct KeysBound;
impl gpui_kit::Global for KeysBound {}

/// Register `manage.` translations and Downloads keyboard shortcuts.
/// Idempotent; the views also call it on construction.
pub fn init(cx: &mut gpui_kit::App) {
    i18n::register();
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    cx.bind_keys([
        gpui_kit::KeyBinding::new("ctrl-v", PasteDownloadLink, Some(DOWNLOADS_CONTEXT)),
        #[cfg(target_os = "macos")]
        gpui_kit::KeyBinding::new("cmd-v", PasteDownloadLink, Some(DOWNLOADS_CONTEXT)),
    ]);
}
