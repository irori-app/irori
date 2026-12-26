use irori_core::{GameId, Runner};
use irori_ui::components::{RestoreListRow, matching_restore_rows};

use super::*;

fn row(runner: Runner, app: &str, title: &str, store: &str) -> RestoreListRow {
    let day = irori_ui::dates::localized_day("2026-12-23T10:00:00Z");
    let sub = t_args("settings.removed_games.removed_on", &[("date", &day)]);
    RestoreListRow::new(
        GameId::new(runner, app).key(),
        title.to_string(),
        Some(sub),
        store.to_string(),
        false,
    )
}

#[test]
fn search_matches_title_or_store_ignoring_case() {
    crate::i18n::register();
    let ext = Runner::extension("custom-store").unwrap();
    let rows = [
        row(Runner::Steam, "1", "Hollow Knight", "Steam"),
        row(Runner::Gog, "2", "Disco Elysium", "GOG"),
        row(ext, "3", "Custom Indie", "Custom Store Display"),
    ];
    assert_eq!(matching_restore_rows(&rows, ""), [0, 1, 2]);
    assert_eq!(matching_restore_rows(&rows, "  "), [0, 1, 2]);
    assert_eq!(matching_restore_rows(&rows, "hollow"), [0]);
    assert_eq!(matching_restore_rows(&rows, "GOG"), [1]);
    assert_eq!(matching_restore_rows(&rows, "custom store"), [2]);
    assert!(matching_restore_rows(&rows, "zelda").is_empty());
}
