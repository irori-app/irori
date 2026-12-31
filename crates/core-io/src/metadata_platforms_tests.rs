use irori_core::{GameInfo, Runner};

use super::*;

fn psn(tags: &[&str]) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Psn),
        app_name: "PPSA08329_00".into(),
        title: "Test".into(),
        tags: tags.iter().map(|s| (*s).to_owned()).collect(),
        ..Default::default()
    }
}

fn emu(system: Option<&str>) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Emulation),
        app_name: "rom".into(),
        title: "Test".into(),
        system: system.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn maps_psn_tags_to_igdb_ids_and_hltb_names() {
    assert_eq!(platforms_for_game(&psn(&["PS5"])), vec![167]);
    assert_eq!(platforms_for_game(&psn(&["PS4"])), vec![48]);
    assert_eq!(platforms_for_game(&psn(&["PS3"])), vec![9]);
    assert_eq!(platforms_for_game(&psn(&["PS Vita"])), vec![46]);
    assert_eq!(platforms_for_game(&psn(&["PS PC"])), vec![6]);
    assert_eq!(platforms_for_game(&psn(&["PS5", "PS4"])), vec![48, 167]);
    assert!(platforms_for_game(&psn(&[])).is_empty());
    assert!(platforms_for_game(&psn(&["Unknown"])).is_empty());

    assert_eq!(psn_platform_name(&["PS5".into()]), Some("PlayStation 5"));
    assert_eq!(psn_platform_name(&["PS4".into()]), Some("PlayStation 4"));
    assert_eq!(psn_platform_name(&["PS3".into()]), Some("PlayStation 3"));
    assert_eq!(
        psn_platform_name(&["PS Vita".into()]),
        Some("PlayStation Vita")
    );
    assert_eq!(psn_platform_name(&["PS PC".into()]), Some("PC"));
    assert_eq!(psn_platform_name(&[]), None);
    assert_eq!(psn_platform_name(&["Other".into()]), None);
}

#[test]
fn maps_emulation_systems_and_leaves_pc_stores_unconstrained() {
    assert_eq!(platforms_for_game(&emu(Some("snes"))), vec![19, 58]);
    assert_eq!(platforms_for_game(&emu(Some("nes"))), vec![18, 51, 99]);
    assert_eq!(platforms_for_game(&emu(Some("ps4"))), vec![48]);
    assert_eq!(platforms_for_game(&emu(Some("switch"))), vec![130]);
    assert!(platforms_for_game(&emu(Some("scummvm"))).is_empty());
    assert!(platforms_for_game(&emu(None)).is_empty());

    for runner in [Runner::Gog, Runner::Steam, Runner::Sideload] {
        let game = GameInfo {
            runner: Some(runner),
            app_name: "id".into(),
            tags: vec!["PS5".into()],
            system: Some("snes".into()),
            ..Default::default()
        };
        assert!(platforms_for_game(&game).is_empty());
    }
}

#[test]
fn skips_pc_lookups_for_emulation_and_unlinked_psn_or_sideload() {
    assert!(skips_pc_lookups(&Runner::Emulation, false));
    assert!(skips_pc_lookups(&Runner::Emulation, true));

    assert!(skips_pc_lookups(&Runner::Psn, false));
    assert!(!skips_pc_lookups(&Runner::Psn, true));

    assert!(skips_pc_lookups(&Runner::Sideload, false));
    assert!(!skips_pc_lookups(&Runner::Sideload, true));

    for pc in [Runner::Steam, Runner::Gog, Runner::Legendary] {
        assert!(!skips_pc_lookups(&pc, false));
        assert!(!skips_pc_lookups(&pc, true));
    }
}
