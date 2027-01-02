//! Which rows the game page's Details and Installation & setup cards show,
//! plus the Grid drawer section customizer entry point.
//!
//! Global defaults live in `iroriUi.hiddenDetailRows` (edited from Settings ->
//! Appearance or the command palette). Per-game overrides live in
//! `iroriHiddenDetailRows` (`GameSettings::hidden_detail_rows`), edited from
//! each game's "Edit rows" button with a 1-click reset back to global defaults.

use gpui_kit::{App, Window};
use irori_core::GameId;
pub(crate) use irori_settings_schema::settings::{DetailRow, DrawerSection};
pub(crate) use irori_ui_dialogs::detail_rows::effective_hidden;

/// Open the global default Details rows dialog (used by the command palette).
pub fn open_detail_rows_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    irori_ui_dialogs::detail_rows::open_detail_rows_dialog(window, cx);
}

/// Open the per-game Details rows dialog for `id`. Changes apply only to this
/// game (`iroriHiddenDetailRows`) and can be reset back to global defaults.
pub fn open_game_detail_rows_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    irori_ui_dialogs::detail_rows::open_game_detail_rows_dialog(id, window, cx);
}

/// Open the Grid drawer section customizer modal.
pub(crate) fn open_drawer_sections_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    irori_ui_dialogs::drawer_sections::open_drawer_sections_dialog(window, cx);
}

#[cfg(test)]
mod tests {
    use irori_settings_schema::settings::{DetailRow, toggled_detail_rows};

    #[test]
    fn row_ids_are_unique_and_hiding_keeps_unknown_ids() {
        let mut ids: Vec<&str> = DetailRow::ALL.iter().map(|r| r.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), DetailRow::ALL.len());

        let hidden = vec!["from_a_later_irori".to_string()];
        let hidden = toggled_detail_rows(&hidden, DetailRow::Publisher, false);
        assert!(!DetailRow::Publisher.shown_in(&hidden));
        assert!(!DetailRow::LastPlayed.shown_in(&hidden));
        let hidden = toggled_detail_rows(&hidden, DetailRow::LastPlayed, true);
        assert!(DetailRow::LastPlayed.shown_in(&hidden));
        let hidden = toggled_detail_rows(&hidden, DetailRow::LastPlayed, false);
        assert!(!DetailRow::LastPlayed.shown_in(&hidden));
        assert!(DetailRow::Developer.shown_in(&hidden));
        let again = toggled_detail_rows(&hidden, DetailRow::Publisher, false);
        assert_eq!(again, hidden);
        let shown = toggled_detail_rows(&hidden, DetailRow::Publisher, true);
        assert_eq!(shown, ["from_a_later_irori"]);
    }
}
