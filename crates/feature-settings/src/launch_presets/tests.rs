use super::*;
use irori_core::Runner;

#[test]
fn names_builtin_presets_by_id() {
    // Joined, so the catalog test doesn't take the stem for a key.
    let stem = ["settings", "presets", "builtin", "steam_deck_handheld"].join(".");
    assert_eq!(builtin_key("builtin:steam-deck-handheld"), Some(stem));
    assert_eq!(builtin_key("user:12ab"), None);
    assert_eq!(setting_label_key("gamescope"), "settings.group.gamescope");
    assert_eq!(
        setting_label_key("showMangohud"),
        "settings.field.show_mangohud.label"
    );
}

#[test]
fn every_preset_key_and_builtin_has_text() {
    let en: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).unwrap();
    for key in irori_core::launch_extras::PRESET_KEYS {
        let label = setting_label_key(key);
        assert_ne!(label, "settings.presets.other_setting", "{key}");
        assert!(en.contains_key(label), "{label}");
    }
    for host in [
        irori_core::HostPlatform::Linux,
        irori_core::HostPlatform::Mac,
        irori_core::HostPlatform::Windows,
    ] {
        for preset in irori_core::launch_extras::builtin_presets(host) {
            let stem = builtin_key(&preset.id).unwrap();
            for part in ["name", "description"] {
                let key = format!("{stem}.{part}");
                assert!(en.contains_key(&key), "{key}");
            }
        }
    }
}

#[test]
fn filters_games_by_title() {
    let games = vec![
        (GameId::new(Runner::Gog, "1"), "Hades".to_string()),
        (GameId::new(Runner::Gog, "2"), "Hades II".to_string()),
        (GameId::new(Runner::Gog, "3"), "Celeste".to_string()),
    ];
    assert_eq!(filter_games(&games, ""), vec![0, 1, 2]);
    assert_eq!(filter_games(&games, " hades "), vec![0, 1]);
    assert!(filter_games(&games, "zelda").is_empty());
}

#[test]
fn older_32_bit_preset_is_flagged_per_game_and_produces_tags() {
    crate::i18n::register();
    let presets = irori_core::launch_extras::builtin_presets(irori_core::HostPlatform::Linux);
    for p in &presets {
        assert_eq!(is_per_game_oriented(p), p.id == "builtin:older-32-bit-game");
        assert!(!preset_tags(p).is_empty(), "{}", p.id);
    }
}

#[test]
fn offers_every_installed_copy_of_an_entry() {
    let copy = |runner, app: &str| {
        let g = irori_core::GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: "Hades".into(),
            is_installed: true,
            ..Default::default()
        };
        std::sync::Arc::new(g.finalize())
    };
    let grouped = irori_services::copies::group(
        vec![copy(Runner::Legendary, "e"), copy(Runner::Gog, "g")],
        &irori_services::UserData::default(),
        true,
        &[],
    );
    let library = irori_services::LibrarySnapshot::new(1, grouped, Default::default());
    assert_eq!(library.games.len(), 1);
    let ids: Vec<GameId> = installed_games(&library)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        ids,
        [
            GameId::new(Runner::Legendary, "e"),
            GameId::new(Runner::Gog, "g")
        ]
    );
}

#[test]
fn hides_nvidia_preset_on_non_nvidia_hosts_for_both_game_and_defaults() {
    let game = FormTarget::Game(GameId::new(Runner::Gog, "witcher"));
    assert!(should_hide_nvidia_preset(&game, Some(false)));
    assert!(should_hide_nvidia_preset(
        &FormTarget::Defaults,
        Some(false)
    ));
    assert!(!should_hide_nvidia_preset(
        &FormTarget::Defaults,
        Some(true)
    ));
    assert!(!should_hide_nvidia_preset(&FormTarget::Defaults, None));
    assert!(!should_hide_nvidia_preset(&FormTarget::App, Some(false)));
}
