use super::*;
use irori_core::InstalledInfo;

#[test]
fn support_reasons() {
    let mut g = GameInfo {
        runner: Some(Runner::Gog),
        cloud_save_enabled: true,
        is_installed: true,
        install: Some(InstalledInfo {
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(CloudSupport::of(&g, true), CloudSupport::Supported);
    assert_eq!(CloudSupport::of(&g, false), CloudSupport::StoreUnsupported);
    if let Some(i) = g.install.as_mut() {
        i.platform = InstallPlatform::Linux;
    }
    assert_eq!(CloudSupport::of(&g, true), CloudSupport::NativeBuild);
    g.is_installed = false;
    assert_eq!(CloudSupport::of(&g, true), CloudSupport::NotInstalled);
    g.cloud_save_enabled = false;
    assert_eq!(CloudSupport::of(&g, true), CloudSupport::GameUnsupported);
    assert!(CloudSupport::GameUnsupported.explanation(&g).is_some());
}

#[test]
fn a_windows_game_played_without_wine_keeps_its_cloud_saves() {
    // On Windows such a game runs natively; cloud saves don't depend on
    // Wine anywhere, only on the store and the game.
    for runner in [Runner::Legendary, Runner::Gog, Runner::Nile] {
        let g = GameInfo {
            runner: Some(runner),
            cloud_save_enabled: true,
            is_installed: true,
            install: Some(InstalledInfo {
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(CloudSupport::of(&g, true), CloudSupport::Supported);
        assert!(CloudSupport::of(&g, true).offers_sheet());
    }
}

#[test]
fn sheet_entry_visibility() {
    assert!(CloudSupport::Supported.offers_sheet());
    assert!(CloudSupport::NotInstalled.offers_sheet());
    assert!(CloudSupport::NativeBuild.offers_sheet());
    assert!(!CloudSupport::StoreUnsupported.offers_sheet());
    assert!(!CloudSupport::GameUnsupported.offers_sheet());
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        cloud_save_enabled: true,
        is_installed: true,
        ..Default::default()
    };
    assert!(!CloudSupport::of(&sideload, true).offers_sheet());
}

fn loc(name: &str, location: &str) -> CloudSaveLocation {
    CloudSaveLocation {
        name: name.into(),
        location: location.into(),
    }
}

#[test]
fn gog_location_decoding() {
    let names = vec!["saves".to_string(), "settings".to_string()];
    assert_eq!(
        decode_locations("/a\n/b", &names),
        vec![loc("saves", "/a"), loc("settings", "/b")]
    );
    assert_eq!(
        decode_locations("settings=/s\nsaves=/x=y", &names),
        vec![loc("settings", "/s"), loc("saves", "/x=y")]
    );
    // Unknown names stay part of the path.
    assert_eq!(
        decode_locations("/p/a=b", &names),
        vec![loc("saves", "/p/a=b")]
    );
    assert_eq!(
        decode_locations("/only", &[]),
        vec![loc(GOG_DEFAULT_LOCATION, "/only")]
    );
    assert!(decode_locations("  \n", &names).is_empty());
}

#[test]
fn gog_location_names_and_values() {
    crate::i18n::register();
    let mut g = GameInfo::default();
    assert_eq!(location_names(&g), vec![GOG_DEFAULT_LOCATION.to_string()]);
    g.gog_save_locations = vec![loc("saves", "<?X?>"), loc("settings", "<?Y?>")];
    assert_eq!(location_names(&g), vec!["saves", "settings"]);
    assert_eq!(
        missing_names(&location_names(&g), &["saves".into()]),
        vec!["settings"]
    );
    assert_eq!(location_label(GOG_DEFAULT_LOCATION), "Saves");
    assert_eq!(location_label("settings"), "Settings");
    assert_eq!(gog_saves_value(&[loc("saves", "  ")]), None);
    assert_eq!(
        gog_saves_value(&[loc("saves", " /a "), loc("settings", "")]),
        Some(serde_json::json!([{ "name": "saves", "location": "/a" }]))
    );
}
