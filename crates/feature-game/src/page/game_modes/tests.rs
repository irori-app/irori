use super::*;

#[test]
fn the_library_entry_s_modes_come_first() {
    let game = GameInfo {
        game_modes: vec![GameMode::Coop],
        ..Default::default()
    };
    let page = [GameMode::Single];
    assert_eq!(shown(&game, Some(&page), false), [GameMode::Coop]);
    let bare = GameInfo::default();
    assert_eq!(shown(&bare, Some(&page), false), [GameMode::Single]);
    assert!(shown(&bare, None, false).is_empty());
    // The user said it has none.
    assert!(shown(&bare, Some(&page), true).is_empty());
}
