use super::*;
use irori_core::Runner;

fn game() -> Route {
    Route::Game(GameId::new(Runner::Gog, "1"))
}

#[test]
fn returning_from_game_settings_keeps_library_behind_the_game() {
    let mut h = History::new(Route::Library);
    h.go(game());
    h.go(Route::GameSettings(
        GameId::new(Runner::Gog, "1"),
        "general".into(),
    ));
    // The settings page's own "Back" button navigates to the game.
    h.go(game());
    assert_eq!(h.current, game());
    assert!(h.back());
    assert_eq!(h.current, Route::Library);
    assert!(!h.back());
}

#[test]
fn returning_from_game_settings_opened_from_library_keeps_library_behind_the_game() {
    let mut h = History::new(Route::Library);
    // Focus layout and library context menus open GameSettings directly from Library.
    h.go(Route::GameSettings(
        GameId::new(Runner::Gog, "1"),
        "general".into(),
    ));
    h.go(game());
    assert_eq!(h.current, game());
    assert!(h.back());
    assert_eq!(h.current, Route::Library);
    assert!(!h.back());
}

#[test]
fn switching_game_settings_sections_keeps_library_behind_the_game() {
    let id = GameId::new(Runner::Gog, "1");
    let mut h = History::new(Route::Library);
    h.go(game());
    h.go(Route::GameSettings(id.clone(), "wine".into()));
    h.go(Route::GameSettings(id, "launch".into()));
    h.go(game());
    assert_eq!(h.current, game());
    assert!(h.back());
    assert_eq!(h.current, Route::Library);
    assert!(!h.back());
}

#[test]
fn returning_after_visiting_game_defaults_keeps_library_behind_the_game() {
    let id = GameId::new(Runner::Gog, "1");
    let mut h = History::new(Route::Library);
    h.go(Route::GameSettings(id, "general".into()));
    h.go(Route::Settings("game-defaults".into()));
    assert!(h.back());
    h.go(game());
    assert_eq!(h.current, game());
    assert!(h.back());
    assert_eq!(h.current, Route::Library);
    assert!(!h.back());
}

#[test]
fn going_somewhere_new_clears_forward() {
    let mut h = History::new(Route::Library);
    h.go(Route::Downloads);
    h.back();
    assert_eq!(h.forward, vec![Route::Downloads]);
    h.go(Route::Stats);
    assert!(h.forward.is_empty());
    assert_eq!(h.back, vec![Route::Library]);
}

#[test]
fn same_route_changes_nothing_and_history_is_bounded() {
    let mut h = History::new(Route::Library);
    assert!(!h.go(Route::Library));
    for i in 0..100 {
        h.go(Route::Settings(format!("s{i}").into()));
    }
    assert_eq!(h.back.len(), HISTORY_LIMIT);
}

#[test]
fn downloads_route_owns_downloads_section() {
    assert_eq!(Route::Downloads.section(), "downloads");
}

#[test]
fn management_routes_highlight_settings_section() {
    assert_eq!(Route::WineManager.section(), "settings");
    assert_eq!(Route::Emulators.section(), "settings");
    assert_eq!(Route::Settings("general".into()).section(), "settings");
    assert_eq!(Route::Stores.section(), "stores");
}
