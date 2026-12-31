//! Interface text of the game page and its workflows (`game.` keys), plus
//! translated labels for core enums whose own labels are English-only.

use std::sync::Once;

use gpui_kit::SharedString;
use irori_core::{InstallPlatform, StatusKind};
use irori_ui::i18n::{Catalogs, t, t_args};

/// Catalogs of this crate, one per language in `irori_ui::i18n::LANGUAGES`.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("game.");

static REGISTER: Once = Once::new();

/// Register [`CATALOGS`] with `irori_ui::i18n`. Runs once however often it
/// is called.
pub(crate) fn register() {
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

/// Present-progressive label of a live status ("Installing", "Verifying"…).
pub(crate) fn status_label(kind: StatusKind) -> SharedString {
    t(match kind {
        StatusKind::Installing => "game.status.installing",
        StatusKind::Importing => "game.status.importing",
        StatusKind::Updating => "game.status.updating",
        StatusKind::Launching => "game.status.launching",
        StatusKind::Playing => "game.status.playing",
        StatusKind::Uninstalling => "game.status.uninstalling",
        StatusKind::Repairing => "game.status.repairing",
        StatusKind::Moving => "game.status.moving",
        StatusKind::Queued => "game.status.queued",
        StatusKind::SyncingSaves => "game.status.syncing_saves",
        StatusKind::Redist => "game.status.redist",
        StatusKind::Extracting => "game.status.extracting",
        StatusKind::Winetricks => "game.status.winetricks",
        StatusKind::Done => "game.status.done",
        StatusKind::Canceled => "game.status.canceled",
        StatusKind::Error => "game.status.error",
    })
}

/// Name of an install platform (operating systems keep their names).
pub(crate) fn platform_label(platform: InstallPlatform) -> SharedString {
    match platform {
        InstallPlatform::Browser => t("game.platform.browser"),
        p => SharedString::from(p.label()),
    }
}

/// Total play time for the stats: "Not played yet" before the first session
/// and "< 1 min" once played for less than a whole minute.
pub(crate) fn playtime_label(minutes: u64, played: bool) -> SharedString {
    match (minutes, played) {
        (0, false) => t("game.info.not_played"),
        (0, true) => t("game.duration.under_minute"),
        _ => format_playtime(minutes),
    }
}

/// Playtime such as "2 h 5 min" or "1,234 h".
pub(crate) fn format_playtime(minutes: u64) -> SharedString {
    irori_ui::i18n::format_playtime_keys(
        minutes,
        "game.duration.minutes",
        "game.duration.hours",
        "game.duration.hours_minutes",
    )
}

/// "{store} is not available" for a store without a backend.
pub(crate) fn store_unavailable(runner: irori_core::Runner) -> anyhow::Error {
    anyhow::anyhow!(t_args(
        "game.error.store_unavailable",
        &[("store", &irori_ui::i18n::runner_name(&runner))]
    ))
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
