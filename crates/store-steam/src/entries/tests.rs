use super::*;

#[test]
fn maps_store_page_categories_to_game_modes() {
    // Portal 2's categories, as its store page lists them.
    let portal2: AppDetails = serde_json::from_value(serde_json::json!({
        "categories": [
            {"id": 2, "description": "Single-player"}, {"id": 1, "description": "Multi-player"},
            {"id": 9, "description": "Co-op"}, {"id": 38, "description": "Online Co-op"},
            {"id": 39, "description": "Shared/Split Screen Co-op"},
            {"id": 24, "description": "Shared/Split Screen"},
            {"id": 22, "description": "Steam Achievements"}, {"id": 23, "description": "Steam Cloud"},
            {"id": 44, "description": "Remote Play Together"}
        ]
    }))
    .unwrap();
    assert_eq!(
        extra_info("620", &portal2).game_modes,
        [
            GameMode::Single,
            GameMode::Coop,
            GameMode::Local,
            GameMode::Online
        ]
    );
    // An older page: "Multi-player" alone is network play.
    assert_eq!(game_modes([2, 1]), [GameMode::Single, GameMode::Online]);
    // Split screen PvP only: no online play is claimed.
    assert_eq!(game_modes([1, 49, 37]), [GameMode::Local]);
    assert_eq!(game_modes([20]), [GameMode::Online, GameMode::Mmo]);
    assert_eq!(game_modes([47, 48]), [GameMode::Coop, GameMode::Online]);
    assert!(game_modes([22, 23, 44]).is_empty());
}

#[test]
fn maps_trailers_with_the_stores_pick_first() {
    let details: AppDetails = serde_json::from_value(serde_json::json!({
        "movies": [
            {"id": 1, "name": "Gameplay ", "mp4": {"480": "https://cdn/g.mp4"}},
            {"id": 2, "name": "Launch", "highlight": true,
             "thumbnail": "https://cdn/l.jpg", "hls_h264": "https://cdn/l.m3u8"},
            {"id": 3, "name": "Nothing"}
        ]
    }))
    .unwrap();
    let info = extra_info("10", &details);
    let names: Vec<&str> = info.videos.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Launch", "Gameplay"]);
    assert_eq!(info.videos[0].url, "https://cdn/l.m3u8");
    assert_eq!(
        info.videos[0].thumbnail.as_deref(),
        Some("https://cdn/l.jpg")
    );
    assert_eq!(info.videos[1].thumbnail, None);
}

#[test]
fn maps_store_page_ratings() {
    let details: AppDetails = serde_json::from_value(serde_json::json!({
        "name": "Rated",
        "ratings": {
            "esrb": {"rating": "e10", "descriptors": "Fantasy Violence\r\nMild Blood",
                     "use_age_gate": "true", "required_age": "10"},
            "pegi": {"rating": "7", "descriptors": "Violence"},
            "cero": {"rating": "b"},
            "dejus": {"rating": "l"},
            "oflc": {"rating": "pg"},
            "steam_germany": {"rating_generated": "1", "rating": "6", "required_age": "6",
                              "banned": "0", "use_age_gate": "0", "descriptors": ""},
            "unknownboard": {"rating": "x"}
        }
    }))
    .unwrap();
    let ratings = age_ratings(&details);
    let titles: Vec<String> = ratings.iter().map(AgeRating::title).collect();
    assert_eq!(
        titles,
        ["CERO B", "ClassInd L", "ESRB E10+", "ACB PG", "PEGI 7"]
    );
    let esrb = &ratings[2];
    assert_eq!(esrb.age, Some(10));
    assert_eq!(esrb.descriptors, ["Fantasy Violence", "Mild Blood"]);
    assert_eq!(extra_info("1", &details).age_ratings, ratings);
    // Pages without ratings have none.
    let bare: AppDetails = serde_json::from_value(serde_json::json!({"ratings": null})).unwrap();
    assert!(age_ratings(&bare).is_empty());
}

#[test]
fn art_prefers_the_cache_then_the_store() {
    let local = LocalArt {
        cover: Some(PathBuf::from(
            "/steam/appcache/librarycache/7/a/library_capsule.jpg",
        )),
        ..Default::default()
    };
    let remote = RemoteArt {
        cover: Some("https://store/cover.jpg".into()),
        hero: Some("https://store/hero.jpg".into()),
        ..Default::default()
    };
    let art = Art::of("7", Some(&local), Some(&remote));
    assert_eq!(
        art.cover,
        "file:///steam/appcache/librarycache/7/a/library_capsule.jpg"
    );
    assert_eq!(art.hero, "https://store/hero.jpg");
    assert!(art.logo.ends_with("/7/logo.png"));
    assert!(needs_remote_assets(None));
    assert!(needs_remote_assets(Some(&remote)));
    let with_platforms = RemoteArt {
        platforms: Some(irori_steam_api::Platforms {
            windows: true,
            mac: false,
            linux: false,
        }),
        hires_checked: true,
        ..remote
    };
    assert!(!needs_remote_assets(Some(&with_platforms)));
}

#[test]
fn remote_2x_upgrades_1x_local_cache_while_local_2x_stays_local() {
    let local_1x = LocalArt {
        icon: None,
        cover: Some(PathBuf::from("/steam/3321460/library_capsule.jpg")),
        hero: Some(PathBuf::from("/steam/3321460/library_hero.jpg")),
        logo: Some(PathBuf::from("/steam/3321460/logo.png")),
        header: Some(PathBuf::from("/steam/3321460/library_header.jpg")),
    };
    let remote_2x = remote_art(&AppAssets {
        appid: 3321460,
        cover: Some("https://cdn/library_capsule.jpg".into()),
        cover_2x: Some("https://cdn/library_capsule_2x.jpg?t=1".into()),
        hero: Some("https://cdn/library_hero.jpg".into()),
        hero_2x: Some("https://cdn/library_hero_2x.jpg?t=1".into()),
        logo: Some("https://cdn/logo.png".into()),
        logo_2x: Some("https://cdn/library_logo_2x.png?t=1".into()),
        header: Some("https://cdn/header.jpg".into()),
        header_2x: Some("https://cdn/header_2x.jpg?t=1".into()),
        main_capsule: Some("https://cdn/capsule_616x353.jpg".into()),
        main_capsule_2x: Some("https://cdn/capsule_616x353_2x.jpg?t=1".into()),
        ..Default::default()
    });
    assert!(remote_2x.hires_checked);
    assert_eq!(
        remote_2x.header.as_deref(),
        Some("https://cdn/capsule_616x353_2x.jpg?t=1")
    );

    let upgraded = Art::of("3321460", Some(&local_1x), Some(&remote_2x));
    assert_eq!(upgraded.cover, "https://cdn/library_capsule_2x.jpg?t=1");
    assert_eq!(upgraded.hero, "https://cdn/library_hero_2x.jpg?t=1");
    assert_eq!(upgraded.logo, "https://cdn/library_logo_2x.png?t=1");
    assert_eq!(upgraded.header, "https://cdn/capsule_616x353_2x.jpg?t=1");

    // Local 2x files stay local with zero network traffic.
    let local_2x = LocalArt {
        icon: None,
        cover: Some(PathBuf::from("/steam/3321460/library_600x900_2x.jpg")),
        hero: Some(PathBuf::from("/steam/3321460/library_hero_2x.jpg")),
        logo: Some(PathBuf::from("/steam/3321460/library_logo_2x.png")),
        header: Some(PathBuf::from("/steam/3321460/header_2x.jpg")),
    };
    let kept_local = Art::of("3321460", Some(&local_2x), Some(&remote_2x));
    assert!(kept_local.cover.starts_with("file://"));
    assert!(kept_local.hero.starts_with("file://"));
    assert!(kept_local.logo.starts_with("file://"));
    assert!(kept_local.header.starts_with("file://"));

    // Older Steam apps where `header_2x` points to 1x `header.jpg` (e.g. Detroit)
    // fall through to `capsule_616x353.jpg` (616x353) instead of 460x215 `header.jpg`.
    let detroit = remote_art(&AppAssets {
        appid: 1222140,
        header: Some("https://cdn/header.jpg?t=1".into()),
        header_2x: Some("https://cdn/header.jpg?t=1".into()),
        main_capsule: Some("https://cdn/capsule_616x353.jpg?t=1".into()),
        ..Default::default()
    });
    assert_eq!(
        detroit.header.as_deref(),
        Some("https://cdn/capsule_616x353.jpg?t=1")
    );
    let detroit_art = Art::of("1222140", Some(&local_1x), Some(&detroit));
    assert_eq!(detroit_art.header, "https://cdn/capsule_616x353.jpg?t=1");
}

#[test]
fn installed_proton_build_reports_windows_on_linux() {
    let proton_app = InstalledApp {
        app_id: "1222140".into(),
        name: "Detroit: Become Human".into(),
        install_path: PathBuf::from("/steam/steamapps/common/Detroit"),
        size_on_disk: 1024,
        build_id: "1".into(),
        last_updated: None,
        manifest: PathBuf::from("/steam/steamapps/appmanifest_1222140.acf"),
        windows_build: true,
        in_bottle: false,
    };
    let info = installed_for(&proton_app, None, None, HostPlatform::Linux);
    assert_eq!(info.installed_platform(), Some(InstallPlatform::Windows));
    assert!(!info.is_linux_native);
    assert_eq!(info.platforms, vec![InstallPlatform::Windows]);

    // Even when the store also ships a Linux build, forcing Proton keeps
    // install.platform == Windows and is_linux_native == false.
    let dual_remote = RemoteArt {
        platforms: Some(irori_steam_api::Platforms {
            windows: true,
            mac: true,
            linux: true,
        }),
        ..Default::default()
    };
    let forced = installed_for(&proton_app, None, Some(&dual_remote), HostPlatform::Linux);
    assert_eq!(forced.installed_platform(), Some(InstallPlatform::Windows));
    assert!(!forced.is_linux_native);
    assert!(forced.is_mac_native);
    assert_eq!(
        forced.platforms,
        vec![
            InstallPlatform::Windows,
            InstallPlatform::Linux,
            InstallPlatform::Mac
        ]
    );

    let native_linux = InstalledApp {
        windows_build: false,
        ..proton_app
    };
    let native = installed_for(&native_linux, None, None, HostPlatform::Linux);
    assert_eq!(native.installed_platform(), Some(InstallPlatform::Linux));
    assert!(native.is_linux_native);
    assert_eq!(native.platforms, vec![InstallPlatform::Linux]);

    let mac = installed_for(&native_linux, None, None, HostPlatform::Mac);
    assert_eq!(mac.installed_platform(), Some(InstallPlatform::Mac));
    assert!(mac.is_mac_native);
    assert_eq!(mac.platforms, vec![InstallPlatform::Mac]);
}

#[test]
fn owned_games_use_cached_store_platforms() {
    let game = LibraryGame {
        app_id: "1222140".into(),
        name: "Detroit: Become Human".into(),
        ..Default::default()
    };
    // Without cached store metadata, do not falsely claim Linux or macOS native.
    let uncached = owned(&game, None, None);
    assert!(uncached.platforms.is_empty());
    assert!(!uncached.is_linux_native);
    assert!(!uncached.is_mac_native);

    let win_only = RemoteArt {
        platforms: Some(irori_steam_api::Platforms {
            windows: true,
            mac: false,
            linux: false,
        }),
        ..Default::default()
    };
    let info = owned(&game, None, Some(&win_only));
    assert_eq!(info.platforms, vec![InstallPlatform::Windows]);
    assert!(!info.is_linux_native);
    assert!(!info.is_mac_native);

    let multi = RemoteArt {
        platforms: Some(irori_steam_api::Platforms {
            windows: true,
            mac: true,
            linux: true,
        }),
        ..Default::default()
    };
    let multi_info = owned(&game, None, Some(&multi));
    assert_eq!(
        multi_info.platforms,
        vec![
            InstallPlatform::Windows,
            InstallPlatform::Linux,
            InstallPlatform::Mac
        ]
    );
    assert!(multi_info.is_linux_native);
    assert!(multi_info.is_mac_native);
}

#[test]
fn same_detects_platform_changes() {
    let app = InstalledApp {
        app_id: "620".into(),
        name: "Portal 2".into(),
        install_path: PathBuf::from("/steam/steamapps/common/Portal 2"),
        size_on_disk: 2048,
        build_id: "7".into(),
        last_updated: None,
        manifest: PathBuf::from("/steam/steamapps/appmanifest_620.acf"),
        windows_build: false,
        in_bottle: false,
    };
    let linux = installed_for(&app, None, None, HostPlatform::Linux);
    assert!(same(&linux, &linux));

    let proton = installed_for(
        &InstalledApp {
            windows_build: true,
            ..app
        },
        None,
        None,
        HostPlatform::Linux,
    );
    assert!(!same(&linux, &proton));

    let game = LibraryGame {
        app_id: "70".into(),
        name: "Half-Life".into(),
        ..Default::default()
    };
    let before = owned(&game, None, None);
    let after = owned(
        &game,
        None,
        Some(&RemoteArt {
            platforms: Some(irori_steam_api::Platforms {
                windows: true,
                mac: false,
                linux: false,
            }),
            ..Default::default()
        }),
    );
    assert!(!same(&before, &after));
}

#[test]
fn owned_games_are_installable_through_steam() {
    let game = LibraryGame {
        app_id: "70".into(),
        name: "Half-Life".into(),
        ..Default::default()
    };
    let info = owned(&game, None, None);
    assert!(!info.is_installed && info.installable);
    assert_eq!(info.runner(), Runner::Steam);
    assert!(
        info.art_wide
            .as_deref()
            .is_some_and(|u| u.ends_with("/70/header.jpg"))
    );
}

#[test]
fn requirements_become_plain_lines() {
    let html = "<strong>Minimum:</strong><br><ul class=\"bb_ul\"><li><strong>OS:</strong> Windows 10<br></li><li><strong>Memory:</strong> 8 GB RAM</li></ul>";
    assert_eq!(plain_text(html), "OS: Windows 10\nMemory: 8 GB RAM");
    assert_eq!(plain_text("A &amp; B"), "A & B");
}

#[test]
fn maps_irori_languages_to_steam_names() {
    assert_eq!(store_language("pt_BR"), "brazilian");
    assert_eq!(store_language("zh_Hans"), "schinese");
    assert_eq!(store_language("en"), "english");
}
