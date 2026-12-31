use super::*;
use irori_extras::wiki::{PcGamingWikiInfo, SteamCompat};

#[test]
fn maps_wiki_anticheat_and_fixes() {
    let wiki = WikiInfo {
        pcgamingwiki: Some(PcGamingWikiInfo {
            page_id: 42,
            steam_id: "570".into(),
            metacritic: GameScore {
                score: "90".into(),
                url_id: "dota-2".into(),
            },
            igdb: GameScore {
                score: "85.6".into(),
                url_id: "dota-2-igdb".into(),
            },
            ..Default::default()
        }),
        steam: Some(SteamCompat {
            protondb: Some(ProtonDbTier::Gold),
            steam_deck: Some(SteamDeckCompat::Verified),
        }),
        ..Default::default()
    };
    let ac = AntiCheatInfo {
        status: AntiCheatStatus::Denied,
        anticheats: vec!["BattlEye".into()],
        reference: "https://example.org/ref".into(),
        ..Default::default()
    };
    let fix = KnownFix {
        winetricks: vec!["vcrun2019".into()],
        wiki_link: Some("https://example.org/wiki".into()),
        ..Default::default()
    };
    let info = assemble("Dota 2", Some(&wiki), Some(&ac), Some(&fix), &["Windows"]);
    assert_eq!(info.protondb_tier.as_deref(), Some("Gold"));
    assert_eq!(
        info.protondb_url.as_deref(),
        Some("https://www.protondb.com/app/570")
    );
    assert_eq!(info.steam_deck, Some(SteamDeckStatus::Verified));
    assert_eq!(info.scores.len(), 2);
    assert_eq!(info.scores[1].score, 86);
    assert_eq!(
        info.scores[1].url.as_deref(),
        Some("https://www.igdb.com/games/dota-2-igdb")
    );
    let report = info.anticheat.as_ref().unwrap();
    assert!(report.status.blocks_multiplayer());
    assert_eq!(report.reference.as_deref(), Some("https://example.org/ref"));
    assert_eq!(info.known_fixes, vec!["Winetricks: vcrun2019".to_string()]);
    assert_eq!(info.wiki_link.as_deref(), Some("https://example.org/wiki"));
    assert!(assemble("x", None, None, None, &["Windows"]).is_empty());
}

#[test]
fn protondb_search_without_steam_id() {
    let info = assemble(
        "Hades: Deluxe",
        Some(&WikiInfo::default()),
        None,
        None,
        &["Windows"],
    );
    assert_eq!(
        info.protondb_url.as_deref(),
        Some("https://www.protondb.com/search?q=Hades+Deluxe")
    );
}

#[test]
fn pc_facts_show_the_platforms_save_folder() {
    use irori_extras::wiki::pcgamingwiki::{SaveFolder, Support};
    let facts = PcFacts {
        hdr: Some(Support::Full),
        controller: Some(Support::Limited),
        saves: vec![
            SaveFolder {
                platform: "Steam".into(),
                path: "<Steam-folder>".into(),
            },
            SaveFolder {
                platform: "Windows".into(),
                path: "%APPDATA%\\Game".into(),
            },
            SaveFolder {
                platform: "Linux".into(),
                path: "~/.local/share/Game".into(),
            },
        ],
        fixes: 2,
        ..Default::default()
    };
    let pc = pc_features(&facts, &["Linux"]).unwrap();
    assert_eq!(pc.save_folder.as_deref(), Some("~/.local/share/Game"));
    assert_eq!(
        pc.features,
        [
            (PcFeature::Hdr, Support::Full),
            (PcFeature::Controller, Support::Limited)
        ]
    );
    let mac = pc_features(&facts, &["OS X"]).unwrap();
    assert_eq!(
        mac.save_folder.as_deref(),
        Some("%APPDATA%\\Game"),
        "not Steam's"
    );
    assert_eq!(pc_features(&PcFacts::default(), &["Windows"]), None);
}

#[test]
fn desktop_hltb_fallback_populates_all_three_milestones_without_overwriting_live() {
    // Missing wiki HLTB gets all 3 milestones from StoreFactsService minutes.
    let mut info = assemble(
        "Hades",
        Some(&WikiInfo::default()),
        None,
        None,
        &["Windows"],
    );
    assert!(info.how_long_to_beat.is_none());
    apply_hltb_fallback(&mut info, Some([1530, 3600, 6240]));
    let hltb = info.how_long_to_beat.as_ref().unwrap();
    assert_eq!(hltb.main, Some(25.5));
    assert_eq!(hltb.main_extra, Some(60.0));
    assert_eq!(hltb.completionist, Some(104.0));
    assert_eq!(hltb.url, None);

    // Partial/legacy fallback (main-only) keeps the other milestones None.
    let mut partial = CompatibilityInfo::default();
    apply_hltb_fallback(&mut partial, Some([20, 0, 0]));
    let hltb = partial.how_long_to_beat.as_ref().unwrap();
    assert_eq!(hltb.main, Some(20.0 / 60.0));
    assert_eq!(hltb.main_extra, None);
    assert_eq!(hltb.completionist, None);

    // Zero or absent fallback leaves how_long_to_beat untouched.
    let mut empty = CompatibilityInfo::default();
    apply_hltb_fallback(&mut empty, Some([0, 0, 0]));
    apply_hltb_fallback(&mut empty, None);
    assert!(empty.how_long_to_beat.is_none());

    // Live wiki HLTB (with its link) is never overwritten by StoreFacts fallback.
    let wiki = WikiInfo {
        howlongtobeat: Some(irori_extras::wiki::HowLongToBeat {
            minutes: [600, 1200, 1800],
            main_story: 10,
            main_extra: 20,
            completionist: 30,
            game_web_link: Some("https://howlongtobeat.com/game/1".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut live = assemble("Hades", Some(&wiki), None, None, &["Windows"]);
    apply_hltb_fallback(&mut live, Some([9999, 9999, 9999]));
    let hltb = live.how_long_to_beat.as_ref().unwrap();
    assert_eq!(hltb.main, Some(10.0));
    assert_eq!(hltb.main_extra, Some(20.0));
    assert_eq!(hltb.completionist, Some(30.0));
    assert_eq!(
        hltb.url.as_deref(),
        Some("https://howlongtobeat.com/game/1")
    );
}

#[test]
fn load_compat_skips_pc_lookups_for_unlinked_psn_only() {
    use irori_core::Runner;
    use irori_extras::wiki::skips_pc_lookups;
    use irori_services::SteamLink;

    let linked = |link: SteamLink| matches!(link, SteamLink::Chosen(_));
    for unlinked in [
        SteamLink::Unknown,
        SteamLink::NoneChosen,
        SteamLink::Wiki(1593500),
        SteamLink::Title(1593500),
    ] {
        assert!(skips_pc_lookups(&Runner::Psn, linked(unlinked)));
    }
    assert!(!skips_pc_lookups(
        &Runner::Psn,
        linked(SteamLink::Chosen(1593500))
    ));
}
