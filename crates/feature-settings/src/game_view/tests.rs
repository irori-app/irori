use super::*;

#[test]
fn steam_note_avoids_duplicating_hud_notice_on_performance() {
    assert!(show_steam_note(Runner::Steam, GameSection::Launch, true));
    assert!(show_steam_note(Runner::Steam, GameSection::Launch, false));
    assert!(!show_steam_note(
        Runner::Steam,
        GameSection::Performance,
        true
    ));
    assert!(show_steam_note(
        Runner::Steam,
        GameSection::Performance,
        false
    ));
    assert!(!show_steam_note(
        Runner::Legendary,
        GameSection::Launch,
        true
    ));
}

#[test]
fn section_ids_round_trip() {
    for s in GameSection::ALL {
        assert_eq!(GameSection::from_id(s.id()), Some(s));
    }
    assert_eq!(GameSection::from_id("sync"), Some(GameSection::CloudSaves));
    assert_eq!(
        GameSection::from_id("other"),
        Some(GameSection::Performance)
    );
    assert_eq!(GameSection::from_id("graphics"), Some(GameSection::Gpu));
    assert_eq!(GameSection::from_id("artwork"), Some(GameSection::Artwork));
    assert_eq!(GameSection::from_id("?"), None);
}
