//! The library's translation catalogs (`library.` keys) and the labels it
//! gives to values owned by other crates (statuses, sort orders, playtime).

use std::sync::Once;

use irori_core::StatusKind;
use irori_services::{LibrarySort, ScoreProvider};
use irori_ui::i18n::{Catalogs, t, t_args};

/// One key-split catalog per interface language, English first.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("library.");

/// Hand [`CATALOGS`] to the translation registry, once per process.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| irori_ui::i18n::register(CATALOGS));
}

/// Label of a game's live status ("Installing", "Verifying"…).
pub(crate) fn status_label(kind: StatusKind) -> String {
    let key = match kind {
        StatusKind::Installing => "library.status.installing",
        StatusKind::Importing => "library.status.importing",
        StatusKind::Updating => "library.status.updating",
        StatusKind::Launching => "library.status.launching",
        StatusKind::Playing => "library.status.playing",
        StatusKind::Uninstalling => "library.status.uninstalling",
        StatusKind::Repairing => "library.status.verifying",
        StatusKind::Moving => "library.status.moving",
        StatusKind::Queued => "library.status.queued",
        StatusKind::SyncingSaves => "library.status.syncing_saves",
        StatusKind::Redist => "library.status.redist",
        StatusKind::Extracting => "library.status.extracting",
        StatusKind::Winetricks => "library.status.winetricks",
        StatusKind::Done => "library.status.done",
        StatusKind::Canceled => "library.status.canceled",
        StatusKind::Error => "library.status.error",
    };
    t(key).to_string()
}

/// "Queued · #2": a waiting download with its place in line, or plain
/// "Queued" when it has none (a paused download that is the queue's own).
pub(crate) fn queued_label(place: Option<usize>) -> String {
    match place {
        Some(place) => t_args("library.status.queued_at", &[("place", &place.to_string())]),
        None => t("library.status.queued"),
    }
    .to_string()
}

/// Name of a sort order.
pub(crate) fn sort_label(sort: LibrarySort) -> String {
    let key = match sort {
        LibrarySort::Title => "library.sort.title",
        LibrarySort::LastPlayed => "library.sort.last_played",
        LibrarySort::Playtime => "library.sort.playtime",
        LibrarySort::InstallSize => "library.sort.install_size",
        LibrarySort::InstalledFirst => "library.sort.installed_first",
        LibrarySort::ReleaseDate => "library.sort.release_date",
        LibrarySort::DateAdded => "library.sort.date_added",
        LibrarySort::Score => "library.sort.score",
        LibrarySort::TimesPlayed => "library.sort.times_played",
        LibrarySort::Rating => "library.sort.rating",
        LibrarySort::RecentActivity => "library.sort.recent_activity",
    };
    t(key).to_string()
}

/// Name of a review score provider (`Any` translated, brand names untouched).
pub(crate) fn score_provider_label(provider: ScoreProvider) -> String {
    match provider {
        ScoreProvider::Default => t("library.sort.score_provider.any").to_string(),
        other => other.brand_name().to_string(),
    }
}

/// Name of a sort order, naming the active review score provider when set.
pub(crate) fn sort_summary_label(sort: LibrarySort, provider: ScoreProvider) -> String {
    if sort == LibrarySort::Score && !provider.is_default() {
        t_args(
            "library.sort.score_with_provider",
            &[("provider", provider.brand_name())],
        )
        .to_string()
    } else {
        sort_label(sort)
    }
}

/// "45 min", "2 h", "2 h 5 min", "1,234 h".
pub(crate) fn playtime(minutes: u64) -> String {
    irori_ui::format::playtime(minutes)
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
