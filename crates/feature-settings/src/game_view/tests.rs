use super::steam_sync::show_steam_note;
use super::*;

#[test]
fn steam_note_avoids_duplicating_hud_notice_on_performance() {
    assert_eq!(
        show_steam_note(Runner::Steam, GameSection::Launch, true),
        !cfg!(target_os = "linux")
    );
    assert_eq!(
        show_steam_note(Runner::Steam, GameSection::Launch, false),
        !cfg!(target_os = "linux")
    );
    assert!(!show_steam_note(
        Runner::Steam,
        GameSection::DisplayPerformance,
        true
    ));
    assert_eq!(
        show_steam_note(Runner::Steam, GameSection::DisplayPerformance, false),
        !cfg!(target_os = "linux")
    );
    assert!(!show_steam_note(
        Runner::Legendary,
        GameSection::Launch,
        true
    ));
}

#[test]
fn section_ids_and_subtab_routes_round_trip() {
    for s in GameSection::ALL {
        assert_eq!(GameSection::from_id(s.id()), Some(s));
    }
    assert_eq!(GameSection::from_id("sync"), Some(GameSection::CloudSaves));
    assert_eq!(
        GameSection::parse_route("other"),
        Some((GameSection::DisplayPerformance, Some("frame-rate")))
    );
    assert_eq!(
        GameSection::parse_route("performance"),
        Some((GameSection::DisplayPerformance, Some("frame-rate")))
    );
    assert_eq!(
        GameSection::parse_route("gamescope"),
        Some((GameSection::DisplayPerformance, Some("gamescope")))
    );
    assert_eq!(
        GameSection::parse_route("graphics"),
        Some((GameSection::DisplayPerformance, Some("display-gpu")))
    );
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
        GameSection::parse_route("upscaling"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("upscaling-frame-gen"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("optiscaler"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("frame-gen"),
        Some((GameSection::FrameGen, None))
    );
    assert_eq!(
        GameSection::parse_route("frame-generation"),
        Some((GameSection::FrameGen, None))
    );
    assert_eq!(
        GameSection::parse_route("mako"),
        Some((GameSection::FrameGen, None))
    );
    assert_eq!(GameSection::from_id("clips"), Some(GameSection::Replay));
    assert_eq!(
        GameSection::parse_route("reshade"),
        Some((GameSection::ShadersHdr, None))
    );
    assert_eq!(
        GameSection::parse_route("renodx"),
        Some((GameSection::ShadersHdr, None))
    );
    assert_eq!(
        GameSection::parse_route("hdr"),
        Some((GameSection::ShadersHdr, None))
    );
    assert_eq!(
        GameSection::parse_route("vkbasalt"),
        Some((GameSection::ShadersHdr, None))
    );
    assert_eq!(
        GameSection::from_id("hex-patches"),
        Some(GameSection::HexPatches)
    );
    assert_eq!(GameSection::from_id("hex"), Some(GameSection::HexPatches));
    assert_eq!(
        GameSection::from_id("ultrawide"),
        Some(GameSection::HexPatches)
    );
    assert_eq!(
        GameSection::parse_route("tools"),
        Some((GameSection::Wine, Some("tools")))
    );
    assert_eq!(
        GameSection::parse_route("winetricks"),
        Some((GameSection::Wine, Some("tools")))
    );
    assert_eq!(GameSection::from_id("?"), None);
}

#[test]
fn optiscaler_and_replay_route_ids_open_dedicated_sections() {
    assert_eq!(
        GameSection::parse_route("optiscaler"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("anr"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("apex"),
        Some((GameSection::OptiScaler, None))
    );
    assert_eq!(
        GameSection::parse_route("frame-gen"),
        Some((GameSection::FrameGen, None))
    );
    assert_eq!(GameSection::from_id("replay"), Some(GameSection::Replay));
    assert_eq!(
        GameSection::from_id("hud"),
        Some(GameSection::PerformanceHud)
    );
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
