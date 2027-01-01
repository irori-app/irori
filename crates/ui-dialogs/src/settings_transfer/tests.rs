use super::*;
use dialog::filter_copy_sources;
use irori_core::Runner;
use irori_services::CopySourceGame;

#[test]
fn export_filename_sanitizes_title() {
    assert_eq!(export_filename("Hades II"), "irori-settings-Hades II.json");
    assert_eq!(export_filename("///"), "irori-settings-game.json");
}

#[test]
fn filter_copy_sources_matches_case_insensitively() {
    let list = vec![
        CopySourceGame {
            id: GameId::new(Runner::Gog, "1"),
            title: "Cyberpunk 2077".into(),
            override_count: 4,
        },
        CopySourceGame {
            id: GameId::new(Runner::Gog, "2"),
            title: "Hades".into(),
            override_count: 2,
        },
    ];
    assert_eq!(filter_copy_sources(&list, "").len(), 2);
    let filtered = filter_copy_sources(&list, "hades");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].title, "Hades");
}
