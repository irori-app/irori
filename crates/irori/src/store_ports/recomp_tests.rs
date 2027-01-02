use super::*;
use irori_core::{EventBus, Runner};
use irori_settings_schema::AppSettings;

#[test]
fn file_mode_and_byod_state_conversions_preserve_all_variants() {
    let modes = [
        (irori_recomp::FileMode::None, FileMode::None),
        (irori_recomp::FileMode::SelfManaged, FileMode::SelfManaged),
        (irori_recomp::FileMode::Folder, FileMode::Folder),
        (irori_recomp::FileMode::Flag, FileMode::Flag),
        (irori_recomp::FileMode::Env, FileMode::Env),
        (irori_recomp::FileMode::Setup, FileMode::Setup),
        (irori_recomp::FileMode::Unknown, FileMode::Unknown),
    ];
    for (src, want) in modes {
        assert_eq!(from_file_mode(src), want);
    }

    assert_eq!(
        from_byod_state(irori_recomp::ByodState::NotNeeded),
        ByodState::NotNeeded
    );
    assert_eq!(
        from_byod_state(irori_recomp::ByodState::Pending),
        ByodState::Pending
    );
    assert_eq!(
        from_byod_state(irori_recomp::ByodState::Linked {
            source: "/roms/sm64.z64".into(),
            relative_target: Some("baserom.us.z64".into()),
            link_kind: irori_recomp::LinkKind::Symlink,
        }),
        ByodState::Linked {
            source: "/roms/sm64.z64".into(),
            relative_target: Some("baserom.us.z64".into()),
        }
    );
}

#[test]
fn from_catalog_preserves_entry_fields_and_grouped_sections() {
    let json = serde_json::json!({
        "origins": [{ "id": "n64", "name": "Nintendo 64" }],
        "titles": [{
            "id": "sm64",
            "name": "Super Mario 64",
            "pick": "sm64-a",
            "why": "Recommended port",
            "pc": ["sm64-a", "sm64-b"]
        }],
        "apps": [
            {
                "id": "sm64-a",
                "name": "SM64 Port A",
                "game": "Super Mario 64",
                "title": "sm64",
                "origin": "n64",
                "repo": "owner/sm64-a",
                "version": "1.0.0",
                "stars": 1234,
                "downloads": 5678,
                "blurb": "Native PC port",
                "needs": "US ROM",
                "systems": ["linux", "windows"],
                "about": {
                    "summary": "Classic 3D platformer",
                    "developer": "Nintendo",
                    "rating": 95,
                    "genres": ["Platformer"]
                },
                "handheld": {
                    "ok": true,
                    "devices": ["Steam Deck"],
                    "n": 12
                },
                "boot": {
                    "kind": "portable",
                    "player_note": "Press F1 for menu",
                    "files": { "how": "folder", "what": "Super Mario 64 (US).z64" }
                }
            },
            {
                "id": "sm64-b",
                "name": "SM64 Port B",
                "title": "sm64",
                "origin": "n64"
            },
            {
                "id": "upcoming-port",
                "name": "Upcoming Port",
                "origin": "n64",
                "soon": true
            }
        ]
    });
    let raw_cat: irori_recomp::Catalog = serde_json::from_value(json).unwrap();
    let trending = irori_recomp::TrendingFeed {
        week: Some("2026-12-25".into()),
        updated: None,
        entries: vec![irori_recomp::TrendingEntry {
            id: "sm64-a".into(),
            rank: 2,
            last: Some(5),
            peak: Some(2),
            weeks: Some(4),
            movement: irori_recomp::TrendingMove::Up,
        }],
    };
    let dto = from_catalog(&raw_cat, Some(&trending), Vec::new());
    assert_eq!(dto.origins.len(), 1);
    assert_eq!(dto.origins[0].id, "n64");
    assert_eq!(dto.grouped_games.len(), 1);
    assert_eq!(dto.coming_soon.len(), 1);

    let group = &dto.grouped_games[0];
    assert_eq!(group.group_name, "Super Mario 64");
    assert_eq!(group.why.as_deref(), Some("Recommended port"));
    assert_eq!(group.alternatives.len(), 1);
    assert_eq!(group.alternatives[0].id, "sm64-b");

    let primary = &group.primary;
    assert_eq!(primary.id, "sm64-a");
    assert_eq!(primary.trending_rank, Some(2));
    assert_eq!(primary.trending_delta, Some(3));
    assert!(!primary.trending_is_new);
    assert_eq!(primary.file_mode, FileMode::Folder);
    assert!(primary.is_easy_setup());
    assert_eq!(primary.requirement_text(), Some("Super Mario 64 (US).z64"));
    assert_eq!(primary.player_note.as_deref(), Some("Press F1 for menu"));
    assert_eq!(
        primary.repo_url().as_deref(),
        Some("https://github.com/owner/sm64-a")
    );
    assert!(primary.supports_steam_deck());
    assert_eq!(primary.about.as_ref().and_then(|a| a.rating), Some(95));
    assert_eq!(primary.handheld.as_ref().and_then(|h| h.reports), Some(12));
}

#[tokio::test]
async fn classify_launch_error_and_offline_store_queries() {
    let dir = tempfile::tempdir().unwrap();
    let layout = irori_recomp::Layout {
        config: dir.path().join("config"),
        cache: dir.path().join("cache"),
        data: dir.path().join("data"),
        ..irori_recomp::Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    let port = new(store);

    let missing_files = anyhow::Error::new(RecompFilesMissing {
        app_name: "sm64".into(),
        title: "SM64".into(),
        requirement: "ROM".into(),
    })
    .context("launching recomp");
    assert_eq!(
        port.classify_launch_error(&missing_files),
        Some(RecompLaunchError::FilesMissing)
    );

    let missing_exe = anyhow::Error::new(RecompExecutableMissing {
        app_name: "sm64".into(),
        title: "SM64".into(),
    })
    .context("launching recomp");
    assert_eq!(
        port.classify_launch_error(&missing_exe),
        Some(RecompLaunchError::ExecutableMissing)
    );

    assert_eq!(
        port.classify_launch_error(&anyhow::anyhow!("other error")),
        None
    );

    assert!(port.catalog_snapshot().is_none());
    assert!(port.recomp_status("nonexistent").is_none());
    assert!(port.pending_setup_apps().is_empty());
    assert!(port.install_dir("nonexistent").is_none());
    assert!(
        port.list_installed_executables("nonexistent")
            .await
            .is_empty()
    );

    let pc_game = InstalledPcGame {
        runner: Runner::Gog,
        title: "Doom".into(),
        alt_titles: vec!["DOOM (1993)".into()],
        install_path: dir.path().join("doom"),
    };
    let converted = to_pc_game(pc_game.clone());
    assert_eq!(converted.runner, Runner::Gog);
    assert_eq!(converted.title, "Doom");
    assert_eq!(converted.alt_titles, vec!["DOOM (1993)"]);
    assert_eq!(converted.install_path, pc_game.install_path);

    assert_eq!(
        irori_ui::store_ports::recomp::DEFAULT_CATALOG_URL,
        irori_recomp::catalog::catalog_url(
            &irori_recomp::Layout {
                config: dir.path().join("config"),
                cache: dir.path().join("cache"),
                data: dir.path().join("data"),
                ..irori_recomp::Layout::default()
            },
            ""
        )
    );
    let sample_path = std::path::Path::new("/games/mario.z64");
    for uses_wine in [false, true] {
        assert_eq!(
            irori_ui::store_ports::recomp::format_path_for_target(sample_path, uses_wine),
            irori_recomp::launch::format_path_for_target(sample_path, uses_wine)
        );
    }
}
