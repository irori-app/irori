use super::*;
use crate::test_support::{StubStore, init_test_paths, win_game};
use irori_core::{Runner, WineKind};
use irori_services::Backend;
use irori_settings_schema::{AppSettings, GameSettings, WineInstallation};
use std::sync::Arc;

#[test]
fn three_layer_inheritance_global_prefix_game_and_reset() {
    let root = init_test_paths();
    let pfx = root.join("pfx-3layer");
    std::fs::create_dir_all(pfx.join("drive_c")).unwrap();

    let g1 = win_game(Runner::Gog, "three-layer-g1", "Witcher");
    let g2 = win_game(Runner::Gog, "three-layer-g2", "Cyberpunk");
    let id1 = g1.id();
    let id2 = g2.id();

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore::new(Runner::Gog, vec![g1, g2]))]
    })
    .unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        backend
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await;

        backend.settings.update_app(|a: &mut AppSettings| {
            a.game.enable_esync = false;
            a.game.enable_hdr = false;
        });

        #[cfg(unix)]
        let pfx_alias = {
            let link = root.join("pfx-3layer-alias");
            if std::fs::symlink_metadata(&link).is_err() {
                std::os::unix::fs::symlink(&pfx, &link).unwrap();
            }
            link
        };
        #[cfg(not(unix))]
        let pfx_alias = pfx.clone();

        use crate::PrefixServiceExt as _;
        backend
            .move_game_to_prefix(&id1, Some(pfx.clone()))
            .unwrap();
        backend.move_game_to_prefix(&id2, Some(pfx_alias)).unwrap();

        let pfx_wine = WineInstallation {
            bin: "/tools/proton-prefix/proton".into(),
            name: "Proton-Prefix".into(),
            kind: WineKind::Proton,
            ..Default::default()
        };
        backend
            .update_prefix_settings(&pfx, "enableEsync", Some(serde_json::json!(true)))
            .await
            .unwrap();
        backend
            .update_prefix_settings(
                &pfx,
                "wineVersion",
                Some(serde_json::to_value(&pfx_wine).unwrap()),
            )
            .await
            .unwrap();

        let eff1 = backend.settings.game(&id1);
        assert!(eff1.enable_esync);
        assert_eq!(eff1.wine_version.name, "Proton-Prefix");

        #[cfg(not(windows))]
        {
            let prov1 = backend.game_prefix_provenance(&id1).unwrap();
            assert!(prov1.is_shared);
            assert_eq!(prov1.shared_games, vec!["Cyberpunk".to_string()]);
            assert!(matches!(
                prov1.sources.get("enableEsync"),
                Some(SettingSource::Prefix { .. })
            ));
        }
        #[cfg(windows)]
        assert!(backend.game_prefix_provenance(&id1).is_none());

        // Layer 3 (Game): game 1 overrides enable_esync back to false via set_game.
        let mut custom = eff1.clone();
        custom.enable_esync = false;
        backend.settings.set_game(&id1, &custom);
        assert!(!backend.settings.game(&id1).enable_esync);
        assert!(backend.settings.game(&id2).enable_esync);
        assert!(
            backend
                .settings
                .overrides(&id1)
                .is_overridden("enableEsync")
        );

        // Resetting game 1's enableEsync returns to PREFIX value (true), not global (false)!
        backend.settings.set_game_value(&id1, "enableEsync", None);
        assert!(backend.settings.game(&id1).enable_esync);

        #[cfg(not(windows))]
        {
            let other_wine = WineInstallation {
                bin: "/tools/wine-custom/bin/wine".into(),
                name: "Wine-Custom".into(),
                kind: WineKind::Wine,
                ..Default::default()
            };
            let conflict = backend
                .check_shared_build_override(&id1, Some(&other_wine))
                .unwrap();
            assert_eq!(conflict.other_games, vec!["Cyberpunk".to_string()]);
            assert!(
                backend
                    .check_shared_build_override(&id1, Some(&pfx_wine))
                    .is_none()
            );
        }
    });
}

#[test]
fn filter_prefix_overrides_rejects_identity_and_recursive_keys() {
    let mut o = GameSettingsOverrides::default();
    o.set("winePrefix", serde_json::json!("/loop"));
    o.set("targetExe", serde_json::json!("game.exe"));
    o.set("launcherArgs", serde_json::json!("--windowed"));
    o.set("enableWineWayland", serde_json::json!(true));
    let filtered = filter_prefix_overrides(&o);
    assert_eq!(filtered.0.len(), 1);
    assert!(filtered.is_overridden("enableWineWayland"));
    let _ = GameSettings::default();
}
