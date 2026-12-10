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
    assert_eq!(
        GameSection::from_id("fps-overlay"),
        Some(GameSection::PerformanceHud)
    );
    assert_eq!(
        GameSection::from_id("in-game-stats"),
        Some(GameSection::PerformanceHud)
    );
    assert_eq!(
        GameSection::from_id("upscaling"),
        Some(GameSection::Optiscaler)
    );
    assert_eq!(
        GameSection::from_id("frame-gen"),
        Some(GameSection::FrameGen)
    );
    assert_eq!(
        GameSection::from_id("frame-generation"),
        Some(GameSection::FrameGen)
    );
    assert_eq!(GameSection::from_id("mako"), Some(GameSection::FrameGen));
    assert_eq!(GameSection::from_id("clips"), Some(GameSection::Replay));
    assert_eq!(GameSection::from_id("reshade"), Some(GameSection::Reshade));
    assert_eq!(GameSection::from_id("renodx"), Some(GameSection::Reshade));
    assert_eq!(GameSection::from_id("hdr"), Some(GameSection::Reshade));
    assert_eq!(
        GameSection::from_id("hex-patches"),
        Some(GameSection::HexPatches)
    );
    assert_eq!(GameSection::from_id("hex"), Some(GameSection::HexPatches));
    assert_eq!(
        GameSection::from_id("ultrawide"),
        Some(GameSection::HexPatches)
    );
    assert_eq!(GameSection::from_id("?"), None);
}

#[test]
fn sidebar_groups_cover_every_section_except_changed_once() {
    let mut seen = std::collections::HashSet::new();
    for group in sidebar::GAME_SIDEBAR_GROUPS {
        for &section in group.sections {
            assert_ne!(section, GameSection::Changed);
            assert!(seen.insert(section), "duplicate section {section:?}");
        }
    }
    for s in GameSection::ALL {
        if s != GameSection::Changed {
            assert!(
                seen.contains(&s),
                "missing section {s:?} from sidebar groups"
            );
        }
    }
}
