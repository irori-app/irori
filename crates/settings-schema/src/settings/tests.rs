use std::path::PathBuf;

use serde_json::{Map, Value};

use irori_core::Runner;

use super::*;

#[test]
fn discord_presence_uses_the_users_application_else_irori() {
    let mut app = AppSettings::default();
    assert!(!app.discord_rpc, "Rich Presence is opt-in");
    assert_eq!(app.discord_application(), None);
    app.discord_rpc = true;
    assert_eq!(
        app.discord_application().as_deref(),
        Some(DISCORD_APPLICATION_ID).filter(|id| !id.is_empty())
    );
    app.discord_client_id = " 123456789012345678 ".into();
    assert_eq!(
        app.discord_application().as_deref(),
        Some("123456789012345678")
    );
    let game: GameSettings = serde_json::from_str("{}").unwrap();
    assert!(game.discord_presence);
    let json = serde_json::to_value(GameSettings {
        discord_presence: false,
        ..GameSettings::default()
    })
    .unwrap();
    assert_eq!(json["iroriDiscordPresence"], false);
}

#[test]
fn appearance_keys_default_and_round_trip() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.density, Density::Comfortable);
    assert_eq!(ui.library_background, LibraryBackground::GameArt);
    assert_eq!(ui.accent_rgb(), None);
    assert!(ui.library_quick_controls);
    assert!(ui.sidebar_recent_games);
    assert!(!ui.cover_categories);
    assert!(ui.group_copies);
    assert!(ui.program_icon_art);
    assert!(!ui.wallpaper_colors);
    assert!(ui.wallpaper_colors_file.is_empty());
    let json = serde_json::to_value(UiPrefs {
        wallpaper_colors: true,
        wallpaper_colors_file: "~/.cache/matugen/irori.json".into(),
        ..UiPrefs::default()
    })
    .unwrap();
    assert_eq!(json["wallpaperColors"], true);
    assert_eq!(json["wallpaperColorsFile"], "~/.cache/matugen/irori.json");
    let ui: UiPrefs = serde_json::from_str(
        r##"{"accentColor":"#3a7BFF","density":"compact","libraryBackground":"game_art","libraryQuickControls":false}"##,
    )
    .unwrap();
    assert!(!ui.library_quick_controls);
    assert!(
        serde_json::from_str::<UiPrefs>(r#"{"coverCategories":true}"#)
            .unwrap()
            .cover_categories
    );
    assert_eq!(ui.accent_rgb(), Some(0x3a7bff));
    assert_eq!(ui.density, Density::Compact);
    assert_eq!(ui.library_background, LibraryBackground::GameArt);
    for bad in ["3a7bff", "#3a7bf", "#3a7bfg", "#3a7bff00"] {
        let ui = UiPrefs {
            accent_color: bad.into(),
            ..UiPrefs::default()
        };
        assert_eq!(ui.accent_rgb(), None, "{bad}");
    }
}

#[test]
fn the_replay_buffer_is_off_and_one_game_may_turn_it_on() {
    let defaults = GameSettings::default();
    assert!(!defaults.replay.enabled);
    let json = serde_json::to_value(&defaults).unwrap();
    assert_eq!(json["iroriReplay"]["seconds"], 60);
    assert_eq!(json["iroriReplay"]["quality"], "very_high");
    // A game's override holds the whole object; missing fields take
    // their defaults.
    let mut overrides = GameSettingsOverrides::default();
    overrides.set(
        "iroriReplay",
        serde_json::json!({"enabled": true, "seconds": 30}),
    );
    let game = overrides.apply(&defaults);
    assert!(game.replay.enabled);
    assert_eq!(game.replay.seconds, 30);
    assert_eq!(game.replay.audio, "desktop");
    let old: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.game.replay, ReplaySettings::default());
}

#[test]
fn ember_keys_load_under_irori_names() {
    let overrides: GameSettingsOverrides = serde_json::from_str(
        r#"{"emberEngine": "duckstation", "embers": 1, "wineVersion": {"name": "w"}}"#,
    )
    .unwrap();
    assert_eq!(overrides.0["iroriEngine"], "duckstation");
    assert!(overrides.0.contains_key("embers"));
    assert!(overrides.0.contains_key("wineVersion"));
    let json = serde_json::to_value(&overrides).unwrap();
    assert!(json.get("iroriEngine").is_some() && json.get("emberEngine").is_none());

    let app: AppSettings =
        serde_json::from_str(r#"{"emberItchIo": true, "emberEngine": "mgba"}"#).unwrap();
    assert!(app.itch_io);
    assert!(!app.game_jolt);
    assert!(app.game_jolt_include_followed);
    assert!(app.game_jolt_include_playlists);
    assert!(!app.game_jolt_show_browser_only);
    assert_eq!(serde_json::to_value(&app).unwrap()["iroriEngine"], "mgba");
}

#[test]
fn library_folders_list_the_default_first_and_each_folder_once() {
    let mut app: AppSettings = serde_json::from_str(
        r#"{"defaultInstallPath": "/games", "iroriLibraryFolders": [
            {"name": "SD card", "path": "/run/media/me/SD"},
            {"name": "Again", "path": "/games/"},
            {"name": "", "path": "/mnt/Big Disk/"},
            {"name": "Nowhere", "path": " "}
        ]}"#,
    )
    .unwrap();
    let folders = app.library_folders();
    let names: Vec<&str> = folders.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["", "SD card", "Big Disk"]);
    assert!(folders[0].is_default() && !folders[2].is_default());
    assert_eq!(folders[0].path, "/games");

    // A game belongs to the deepest folder holding it.
    app.library_folders.push(LibraryFolder {
        name: "Inner".into(),
        path: "/games/inner".into(),
    });
    let folders = app.library_folders();
    let of = |p: &str| library_folder_of(&folders, std::path::Path::new(p));
    assert_eq!(of("/games/Hades"), Some(0));
    assert_eq!(of("/games/inner/GOG/Hades"), Some(3));
    assert_eq!(of("/run/media/me/SD/Celeste"), Some(1));
    assert_eq!(of("/elsewhere/Celeste"), None);
    // `/games2` is not inside `/games`.
    assert_eq!(of("/games2/Hades"), None);

    // Each folder gets the stores' own folders like the default one.
    app.install_per_store = true;
    assert_eq!(
        app.install_folder_in("/run/media/me/SD", &Runner::Gog),
        "/run/media/me/SD/GOG"
    );
    assert_eq!(
        app.install_folder_in("/run/media/me/SD", &Runner::Sideload),
        "/run/media/me/SD"
    );
    // Older settings without the list read as before.
    let old: AppSettings = serde_json::from_str(r#"{"defaultInstallPath": "/g"}"#).unwrap();
    assert_eq!(old.library_folders().len(), 1);
}

#[test]
fn stores_can_install_in_folders_of_their_own() {
    let mut app: AppSettings =
        serde_json::from_str(r#"{"defaultInstallPath": "~/Games/Irori/"}"#).unwrap();
    assert!(!app.install_per_store, "off unless the user turns it on");
    assert_eq!(app.install_folder(&Runner::Gog), "~/Games/Irori/");
    app.install_per_store = true;
    assert_eq!(app.install_folder(&Runner::Gog), "~/Games/Irori/GOG");
    assert_eq!(
        app.install_folder(&Runner::Legendary),
        "~/Games/Irori/Epic Games"
    );
    assert_eq!(app.install_folder(&Runner::Itch), "~/Games/Irori/itch.io");
    assert_eq!(
        app.install_folder(&Runner::GameJolt),
        "~/Games/Irori/Game Jolt"
    );
    assert_eq!(
        app.install_folder(&Runner::BattleNet),
        "~/Games/Irori/Battle.net"
    );
    assert_eq!(app.install_folder(&Runner::Recomp), "~/Games/Irori/Recomp");
    // Games Irori doesn't download keep the folder itself.
    assert_eq!(app.install_folder(&Runner::Sideload), "~/Games/Irori/");
    assert_eq!(app.install_folder(&Runner::Steam), "~/Games/Irori/");
    app.default_install_path = r"D:\Games".into();
    assert_eq!(app.install_folder(&Runner::Nile), r"D:\Games\Amazon Games");
    app.default_install_path = String::new();
    assert_eq!(app.install_folder(&Runner::Gog), "");
    let json = serde_json::to_value(&app).unwrap();
    assert_eq!(json["iroriInstallPerStore"], true);
}

#[test]
fn gpu_and_frame_generation_keys() {
    let gs: GameSettings = serde_json::from_str(
        r#"{"iroriGpu": "0000:03:00.0", "iroriSmoothMotion": true,
            "iroriLsfg": {"enabled": true, "multiplier": 3}}"#,
    )
    .unwrap();
    assert_eq!(gs.gpu, "0000:03:00.0");
    assert!(gs.smooth_motion && !gs.nvidia_reflex);
    assert_eq!(gs.lsfg.multiplier, 3);
    assert_eq!(gs.lsfg.flow_scale, 100, "missing keys keep their defaults");
    assert_eq!(
        gs.lsfg.active_layer(),
        Some(FrameGenLayer::LsfgVk),
        "settings from before MAKO keep lsfg-vk"
    );
    let mako: LsfgSettings = serde_json::from_str(r#"{"enabled": true, "layer": "mako"}"#).unwrap();
    assert_eq!(mako.active_layer(), Some(FrameGenLayer::Mako));
    let newer: LsfgSettings =
        serde_json::from_str(r#"{"enabled": true, "layer": "something-new"}"#).unwrap();
    assert_eq!(newer.active_layer(), None);
    assert_eq!(LsfgSettings::default().active_layer(), None);
    let json = serde_json::to_value(GameSettings::default()).unwrap();
    assert_eq!(json["iroriGpu"], "");
    assert_eq!(json["iroriWindowsGpu"], "");
    let gs: GameSettings =
        serde_json::from_str(r#"{"iroriWindowsGpu": "highPerformance"}"#).unwrap();
    assert_eq!(gs.windows_gpu, "highPerformance");
    assert_eq!(json["iroriHideGpu"], "");
    let gs: GameSettings =
        serde_json::from_str(r#"{"iroriHideGpu": "PCI\\VEN_10DE&DEV_2484\\4&1"}"#).unwrap();
    assert_eq!(gs.hide_gpu, r"PCI\VEN_10DE&DEV_2484\4&1");
    assert_eq!(json["iroriLsfg"]["multiplier"], 2);
    assert_eq!(json["iroriLsfg"]["performanceMode"], false);
    assert_eq!(json["iroriLsfg"]["lsfgModel"], "");
    assert_eq!(json["iroriLsfg"]["colorSpace"], "");
    assert_eq!(json["iroriLsfg"]["transferFunction"], "");

    // lsfg-vk 2.1.0 model + HDR color management helpers and round-trip.
    let hdr: LsfgSettings = serde_json::from_str(
        r#"{"enabled": true, "lsfgModel": "LSFG-4.0", "colorSpace": "scRGB", "transferFunction": "Linear"}"#,
    )
    .unwrap();
    assert_eq!(hdr.normalized_lsfg_model(), LSFG_MODEL_4_0);
    assert_eq!(hdr.normalized_color_space(), LSFG_COLOR_SPACE_SCRGB);
    assert_eq!(hdr.normalized_transfer_function(), LSFG_TRANSFER_LINEAR);
    assert!(hdr.is_hdr_color_space());
    assert_eq!(
        LsfgSettings::default_transfer_for_color_space(LSFG_COLOR_SPACE_SCRGB),
        LSFG_TRANSFER_LINEAR
    );
    assert_eq!(
        LsfgSettings::default_transfer_for_color_space(LSFG_COLOR_SPACE_HDR10),
        LSFG_TRANSFER_PQ
    );
    assert_eq!(
        LsfgSettings::default_transfer_for_color_space(LSFG_COLOR_SPACE_DCIP3),
        LSFG_TRANSFER_DCIP3
    );
    assert_eq!(LsfgSettings::default_transfer_for_color_space("srgb"), "");
}

#[test]
fn app_update_check_is_on_unless_turned_off() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(app.check_for_app_updates);
    let app: AppSettings = serde_json::from_str(r#"{"iroriCheckForAppUpdates": false}"#).unwrap();
    assert!(!app.check_for_app_updates);
}

#[test]
fn network_policy_reads_and_defaults() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.network_mode, irori_core::NetworkMode::Auto);
    assert_eq!(app.network_timeout, 0);
    let app: AppSettings =
        serde_json::from_str(r#"{"iroriNetworkMode": "offline", "iroriNetworkTimeout": 180}"#)
            .unwrap();
    assert_eq!(app.network_mode, irori_core::NetworkMode::Offline);
    assert_eq!(app.network_timeout, 180);
}

#[test]
fn save_snapshots_are_kept_unless_turned_off() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.save_snapshots, DEFAULT_SAVE_SNAPSHOTS);
    let app: AppSettings = serde_json::from_str(r#"{"iroriSaveSnapshots": 0}"#).unwrap();
    assert_eq!(app.save_snapshots, 0);
}

#[test]
fn deals_show_unless_turned_off() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(app.deals);
    assert_eq!(app.deals_region, "");
    assert_eq!(app.deals_layout, DealsLayout::Grid);
    assert!(app.deals_hide_owned);
    assert!(app.deals_hidden_stores.is_empty());
    let app: AppSettings = serde_json::from_str(
        r#"{"iroriDeals": false, "iroriDealsRegion": "BR", "iroriDealsLayout": "list", "iroriDealsHideOwned": false, "iroriDealsHiddenStores": ["fanatical", "humble"]}"#,
    )
    .unwrap();
    assert!(!app.deals);
    assert_eq!(app.deals_region, "BR");
    assert_eq!(app.deals_layout, DealsLayout::List);
    assert!(!app.deals_hide_owned);
    assert_eq!(app.deals_hidden_stores, vec!["fanatical", "humble"]);
}

#[test]
fn ui_prefs_from_older_files_keep_defaults() {
    let ui: UiPrefs = serde_json::from_str(r#"{"fontSize":18}"#).unwrap();
    assert!(ui.big_picture_in_game_mode);
    assert_eq!(ui.big_picture_zoom(), 1.0);
    // Legacy `stores` objects from v1.3.1 configs are ignored cleanly.
    let ui: UiPrefs = serde_json::from_str(
        r#"{"stores":{"epic":false},"bigPictureScale":400,"bigPictureInGameMode":false}"#,
    )
    .unwrap();
    assert_eq!(ui.big_picture_zoom(), 2.0);
    assert!(!ui.big_picture_in_game_mode);
    let ui: UiPrefs = serde_json::from_str(
        r#"{"bigPictureLayout":"carousel","bigPictureTheme":"user:x","bigPictureOnController":true}"#,
    )
    .unwrap();
    assert_eq!(ui.big_picture_layout, "carousel");
    assert_eq!(ui.big_picture_theme, "user:x");
    assert!(ui.big_picture_on_controller);
    assert!(!UiPrefs::default().big_picture_on_controller);
    assert!(ui.big_picture_fullscreen, "fullscreen unless turned off");
    let ui: UiPrefs = serde_json::from_str(r#"{"bigPictureFullscreen":false}"#).unwrap();
    assert!(!ui.big_picture_fullscreen);
    assert!(ui.big_picture_scale_auto, "auto scale defaults on");
}

#[test]
fn big_picture_zoom_for_auto_and_manual_scales() {
    let mut ui = UiPrefs::default();
    assert!(ui.big_picture_scale_auto);
    assert_eq!(ui.big_picture_zoom_for(800.0), 1.0);
    assert_eq!(ui.big_picture_zoom_for(1080.0), 1.25);
    assert_eq!(ui.big_picture_zoom_for(1440.0), 1.5);
    assert_eq!(ui.big_picture_zoom_for(2160.0), 2.5);
    assert_eq!(ui.big_picture_zoom_for(3200.0), 3.0);

    ui.big_picture_scale_auto = false;
    ui.big_picture_scale = 175;
    assert_eq!(ui.big_picture_zoom_for(2160.0), 1.75);
}

#[test]
fn steam_local_defaults_on_for_legacy_configs_and_round_trips() {
    let legacy: AppSettings = serde_json::from_str(r#"{"iroriUi":{"stores":{"steam":false}}}"#)
        .expect("legacy config with removed stores key still parses");
    assert!(legacy.steam_local);
    let off: AppSettings =
        serde_json::from_str(r#"{"iroriSteamLocal":false}"#).expect("steam_local parses");
    assert!(!off.steam_local);
    let serialized = serde_json::to_string(&off).expect("serializes");
    assert!(serialized.contains(r#""iroriSteamLocal":false"#));
}

#[test]
fn steam_silent_launch_defaults_on_and_round_trips() {
    assert!(AppSettings::default().steam_silent_launch);
    let legacy: AppSettings = serde_json::from_str("{}").expect("empty config parses");
    assert!(legacy.steam_silent_launch);
    let off: AppSettings = serde_json::from_str(r#"{"iroriSteamSilentLaunch":false}"#)
        .expect("steam_silent_launch parses");
    assert!(!off.steam_silent_launch);
    let serialized = serde_json::to_string(&off).expect("serializes");
    assert!(serialized.contains(r#""iroriSteamSilentLaunch":false"#));
}

#[test]
fn steam_china_defaults_off_and_round_trips() {
    let defaults = AppSettings::default();
    assert!(!defaults.steam_china);
    let serialized_default = serde_json::to_string(&defaults).expect("serializes");
    assert!(!serialized_default.contains("iroriSteamChina"));
    let legacy: AppSettings = serde_json::from_str("{}").expect("empty config parses");
    assert!(!legacy.steam_china);
    let on: AppSettings =
        serde_json::from_str(r#"{"iroriSteamChina":true}"#).expect("steam_china parses");
    assert!(on.steam_china);
    let serialized = serde_json::to_string(&on).expect("serializes");
    assert!(serialized.contains(r#""iroriSteamChina":true"#));
}

#[test]
fn effective_steam_client_args_combines_and_deduplicates() {
    let mut app = AppSettings::default();
    assert!(app.effective_steam_client_args(false).is_empty());

    app.steam_china = true;
    assert_eq!(app.effective_steam_client_args(false), vec!["-steamchina"]);

    app.steam_client_args = "-nochatui".into();
    assert_eq!(
        app.effective_steam_client_args(false),
        vec!["-steamchina", "-nochatui"]
    );

    // Redundant -steamchina in freeform args is deduplicated case-insensitively.
    app.steam_client_args = "-SteamChina -nochatui".into();
    assert_eq!(
        app.effective_steam_client_args(false),
        vec!["-SteamChina", "-nochatui"]
    );

    // Windows quoting preserves backslashes for macOS Windows Steam bottles.
    app.steam_client_args = r#"-log C:\Steam\logs"#.into();
    assert_eq!(
        app.effective_steam_client_args(true),
        vec!["-steamchina", "-log", r"C:\Steam\logs"]
    );
}

#[test]
fn migrate_legacy_steam_china_extracts_flag_and_preserves_other_args() {
    let mut only_china = AppSettings {
        steam_client_args: "-steamchina".into(),
        ..Default::default()
    };
    assert!(only_china.migrate_legacy_steam_china());
    assert!(only_china.steam_china);
    assert!(only_china.steam_client_args.is_empty());

    let mut mixed = AppSettings {
        steam_client_args: r#"-foo "bar baz" -SteamChina -nochatui"#.into(),
        ..Default::default()
    };
    assert!(mixed.migrate_legacy_steam_china());
    assert!(mixed.steam_china);
    assert_eq!(mixed.steam_client_args, r#"-foo "bar baz" -nochatui"#);

    let mut unrelated = AppSettings {
        steam_client_args: "-nochatui".into(),
        ..Default::default()
    };
    assert!(!unrelated.migrate_legacy_steam_china());
    assert!(!unrelated.steam_china);
    assert_eq!(unrelated.steam_client_args, "-nochatui");
}

#[test]
fn steam_client_args_defaults_empty_and_round_trips() {
    let defaults = AppSettings::default();
    assert!(defaults.steam_client_args.is_empty());
    let serialized_default = serde_json::to_string(&defaults).expect("serializes");
    assert!(!serialized_default.contains("iroriSteamClientArgs"));
    let legacy: AppSettings = serde_json::from_str("{}").expect("empty config parses");
    assert!(legacy.steam_client_args.is_empty());
    let custom: AppSettings = serde_json::from_str(r#"{"iroriSteamClientArgs":"-steamchina"}"#)
        .expect("steam_client_args parses");
    assert_eq!(custom.steam_client_args, "-steamchina");
    let serialized = serde_json::to_string(&custom).expect("serializes");
    assert!(serialized.contains(r#""iroriSteamClientArgs":"-steamchina""#));
}

#[test]
fn steam_sync_collections_defaults_off_and_round_trips() {
    assert!(!AppSettings::default().steam_sync_collections);
    let legacy: AppSettings = serde_json::from_str("{}").expect("empty config parses");
    assert!(!legacy.steam_sync_collections);
    let on: AppSettings = serde_json::from_str(r#"{"iroriSteamSyncCollections":true}"#)
        .expect("steam_sync_collections parses");
    assert!(on.steam_sync_collections);
    let serialized = serde_json::to_string(&on).expect("serializes");
    assert!(serialized.contains(r#""iroriSteamSyncCollections":true"#));
}

#[test]
fn keyless_metadata_fallbacks_default_on_and_pins_round_trip() {
    let defaults = AppSettings::default();
    assert!(defaults.gamedb);
    assert!(defaults.lutris);
    assert!(defaults.wikipedia);

    let legacy: AppSettings = serde_json::from_str("{}").expect("empty config parses");
    assert!(legacy.gamedb);
    assert!(legacy.lutris);
    assert!(legacy.wikipedia);

    let disabled: AppSettings =
        serde_json::from_str(r#"{"iroriGameDb":false,"iroriLutris":false,"iroriWikipedia":false}"#)
            .expect("disabled metadata flags parse");
    assert!(!disabled.gamedb);
    assert!(!disabled.lutris);
    assert!(!disabled.wikipedia);

    let game: GameSettings = serde_json::from_str(
        r#"{"iroriGameDbId":"1942","iroriLaunchBoxId":"42","iroriLutrisSlug":"portal-2"}"#,
    )
    .expect("source pins parse");
    assert_eq!(game.gamedb_id, "1942");
    assert_eq!(game.launchbox_id, "42");
    assert_eq!(game.lutris_slug, "portal-2");

    let serialized_app = serde_json::to_value(&disabled).expect("app serializes");
    assert_eq!(serialized_app["iroriGameDb"], false);
    assert_eq!(serialized_app["iroriLutris"], false);
    assert_eq!(serialized_app["iroriWikipedia"], false);

    let serialized_game = serde_json::to_value(&game).expect("game serializes");
    assert_eq!(serialized_game["iroriGameDbId"], "1942");
    assert_eq!(serialized_game["iroriLaunchBoxId"], "42");
    assert_eq!(serialized_game["iroriLutrisSlug"], "portal-2");
}

#[test]
fn a_click_opens_the_drawer_unless_turned_off() {
    assert!(UiPrefs::default().library_open_details_on_select);
    let ui: UiPrefs = serde_json::from_str(r#"{"libraryOpenDetailsOnSelect":false}"#).unwrap();
    assert!(!ui.library_open_details_on_select);
}

#[test]
fn focus_covers_are_medium_unless_chosen() {
    assert_eq!(
        UiPrefs::default().library_focus_cover_size,
        FocusCoverSize::Medium
    );
    let ui: UiPrefs = serde_json::from_str(r#"{"libraryFocusCoverSize":"large"}"#).unwrap();
    assert_eq!(ui.library_focus_cover_size, FocusCoverSize::Large);
    // A size a newer Irori writes doesn't lose the other settings.
    let ui: UiPrefs =
        serde_json::from_str(r#"{"libraryFocusCoverSize":"huge","tileSize":9.0}"#).unwrap();
    assert_eq!(ui.library_focus_cover_size, FocusCoverSize::Medium);
    assert_eq!(ui.tile_size, 9.0);
}

#[test]
fn focus_sidebar_mode_and_list_prefs_default_and_fallback() {
    let def = UiPrefs::default();
    assert_eq!(def.library_focus_sidebar_mode, FocusSidebarMode::Covers);
    assert_eq!(def.library_focus_list_width, 19.0);

    let ui: UiPrefs =
        serde_json::from_str(r#"{"libraryFocusSidebarMode":"list","libraryFocusListWidth":22.5}"#)
            .unwrap();
    assert_eq!(ui.library_focus_sidebar_mode, FocusSidebarMode::List);
    assert_eq!(ui.library_focus_list_width, 22.5);

    // Unknown enum variants from newer versions fall back cleanly without dropping siblings.
    let fallback: UiPrefs =
        serde_json::from_str(r#"{"libraryFocusSidebarMode":"carousel","tileSize":12.0}"#).unwrap();
    assert_eq!(
        fallback.library_focus_sidebar_mode,
        FocusSidebarMode::Covers
    );
    assert_eq!(fallback.tile_size, 12.0);
}

#[test]
fn the_layout_follows_the_window_only_when_asked() {
    assert!(!UiPrefs::default().library_auto_layout);
    let ui: UiPrefs = serde_json::from_str(r#"{"libraryAutoLayout":true}"#).unwrap();
    assert!(ui.library_auto_layout);
}

#[test]
fn covers_are_boxes_unless_another_shape_is_chosen() {
    assert_eq!(UiPrefs::default().cover_shape, CoverShape::Portrait);
    let ui: UiPrefs = serde_json::from_str(r#"{"coverShape":"banner"}"#).unwrap();
    assert_eq!(ui.cover_shape, CoverShape::Banner);
    assert!(CoverShape::Banner.ratio() < 1.0 && CoverShape::Square.ratio() == 1.0);
    let ui: UiPrefs = serde_json::from_str(r#"{"coverShape":"hexagon","tileSize":9.0}"#).unwrap();
    assert_eq!(ui.cover_shape, CoverShape::Portrait);
    assert_eq!(ui.tile_size, 9.0);
}

#[test]
fn covers_are_cropped_unless_drawn_whole() {
    assert_eq!(UiPrefs::default().cover_fit, CoverFit::Crop);
    let ui: UiPrefs = serde_json::from_str(r#"{"coverFit":"whole"}"#).unwrap();
    assert_eq!(ui.cover_fit, CoverFit::Whole);
}

#[test]
fn store_badges_show_on_hover_and_not_for_one_store_by_default() {
    let ui = UiPrefs::default();
    assert!(ui.show_store_badges && !ui.store_badges_always && !ui.store_badges_one_store);
    let ui: UiPrefs =
        serde_json::from_str(r#"{"storeBadgesAlways":true,"storeBadgesOneStore":true}"#).unwrap();
    assert!(ui.store_badges_always && ui.store_badges_one_store);
}

#[test]
fn cover_options_read_their_keys_and_default_to_todays_look() {
    let ui = UiPrefs::default();
    assert_eq!(ui.cover_corners, CoverCorners::Rounded);
    assert_eq!(ui.cover_caption, CoverCaption::Full);
    assert_eq!(ui.cover_hover, CoverHover::Lift);
    assert!(ui.cover_favourite);
    let ui: UiPrefs = serde_json::from_str(
        r#"{"coverCorners":"square","coverCaption":"title","coverHover":"outline","coverFavourite":false}"#,
    )
    .unwrap();
    assert_eq!(ui.cover_corners, CoverCorners::Square);
    assert_eq!(ui.cover_caption, CoverCaption::Title);
    assert_eq!(ui.cover_hover, CoverHover::Outline);
    assert!(!ui.cover_favourite);
}

#[test]
fn holding_a_button_opens_big_picture_after_a_second_by_default() {
    let ui = UiPrefs::default();
    assert_eq!(ui.big_picture_hold_button, HoldButton::Start);
    assert_eq!(ui.big_picture_hold(), std::time::Duration::from_secs(1));
    let ui: UiPrefs =
        serde_json::from_str(r#"{"bigPictureHoldButton":"select","bigPictureHoldMs":20}"#).unwrap();
    assert_eq!(ui.big_picture_hold_button, HoldButton::Select);
    assert_eq!(ui.big_picture_hold(), std::time::Duration::from_millis(300));
    let ui: UiPrefs = serde_json::from_str(
        r#"{"bigPictureHoldButton":"guide-and-start","bigPictureHoldMs":90000}"#,
    )
    .unwrap();
    assert_eq!(ui.big_picture_hold_button, HoldButton::Start, "unknown");
    assert_eq!(ui.big_picture_hold(), std::time::Duration::from_secs(3));
    let json = serde_json::to_value(UiPrefs {
        big_picture_hold_button: HoldButton::Off,
        ..UiPrefs::default()
    })
    .unwrap();
    assert_eq!(json["bigPictureHoldButton"], "off");
    assert_eq!(json["bigPictureHoldMs"], 1000);
    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back.big_picture_hold_button, HoldButton::Off);
    let guide_json = serde_json::to_value(UiPrefs {
        big_picture_hold_button: HoldButton::Guide,
        ..UiPrefs::default()
    })
    .unwrap();
    assert_eq!(guide_json["bigPictureHoldButton"], "guide");
    let back_guide: UiPrefs = serde_json::from_value(guide_json).unwrap();
    assert_eq!(back_guide.big_picture_hold_button, HoldButton::Guide);
}

#[test]
fn the_frame_limiter_reads_leniently() {
    let gs: GameSettings =
        serde_json::from_str(r#"{"iroriFpsLimiter":"mangohud","iroriMangohudHidden":true}"#)
            .unwrap();
    assert_eq!(gs.fps_limiter, FpsLimiter::MangoHud);
    assert!(gs.mangohud_hidden);
    let gs: GameSettings = serde_json::from_str(r#"{"iroriFpsLimiter":"vsync"}"#).unwrap();
    assert_eq!(gs.fps_limiter, FpsLimiter::Auto, "unknown");
    let json = serde_json::to_value(GameSettings::default()).unwrap();
    assert_eq!(json["iroriFpsLimiter"], "auto");
    let back = serde_json::to_value(GameSettings {
        fps_limiter: FpsLimiter::MangoHud,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(back["iroriFpsLimiter"], "mangohud");
}

#[test]
fn overlay_options_default_on_and_read_leniently() {
    // Settings written before the options existed keep the overlay as it
    // was: on or off, chords and the notice on, a 5% step, centred.
    let old: OverlayPrefs = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
    assert_eq!(
        old,
        OverlayPrefs {
            enabled: true,
            ..OverlayPrefs::default()
        }
    );
    assert!(old.screenshot_chord && old.volume_chords && old.level_notice && old.back_start);
    assert_eq!(old.volume_step(), 5);
    let set: OverlayPrefs = serde_json::from_str(
        r#"{"side":"right","volumeStep":0,"volumeChords":false,"levelNotice":false}"#,
    )
    .unwrap();
    assert_eq!(set.side, OverlaySide::Right);
    assert_eq!(set.volume_step(), 1, "at least 1%");
    assert!(!set.volume_chords && !set.level_notice);
    let newer: OverlayPrefs = serde_json::from_str(r#"{"side":"top","volumeStep":90}"#).unwrap();
    assert_eq!(newer.side, OverlaySide::Center, "unknown side");
    assert_eq!(newer.volume_step(), 25);
    let json = serde_json::to_value(OverlayPrefs::default()).unwrap();
    assert_eq!(json["enabled"], false);
    assert_eq!(json["side"], "right");
    assert_eq!(json["volumeStep"], 5);
    assert_eq!(json["backStart"], true);
    assert!(json.get("favorites").is_none());
    for favorites in [vec![], vec!["hud".to_owned(), "fps".to_owned()]] {
        let options = OverlayPrefs {
            favorites: Some(favorites),
            ..Default::default()
        };
        let stored = serde_json::to_vec(&options).unwrap();
        assert_eq!(
            serde_json::from_slice::<OverlayPrefs>(&stored).unwrap(),
            options
        );
    }
}

#[test]
fn overrides_layer_on_defaults() {
    let defaults = GameSettings::default();
    let mut changed = defaults.clone();
    changed.show_fps = true;
    changed.launcher_args = "-dx11".into();
    let o = GameSettingsOverrides::diff(&defaults, &changed);
    assert_eq!(o.0.len(), 2);
    assert!(o.is_overridden("showFps"));
    assert_eq!(o.apply(&defaults), changed);
}

#[test]
fn game_variables_merge_over_the_defaults() {
    let var = |k: &str, v: &str| EnvVar {
        key: k.into(),
        value: v.into(),
    };
    let mut defaults = GameSettings {
        environment_options: vec![var("FOO", "1"), var("BAR", "2")],
        ..Default::default()
    };
    let mut game = GameSettingsOverrides::default();
    game.set(
        "enviromentOptions",
        serde_json::json!([{"key": "PROTON_USE_XALIA", "value": "0"}]),
    );
    assert_eq!(
        game.apply(&defaults).environment_options,
        vec![
            var("FOO", "1"),
            var("BAR", "2"),
            var("PROTON_USE_XALIA", "0")
        ]
    );

    // A game that copied the whole list before reads the same, and a
    // variable added to the defaults since reaches it too.
    game.set(
        "enviromentOptions",
        serde_json::json!([
            {"key": "FOO", "value": "1"},
            {"key": "BAR", "value": "9"},
        ]),
    );
    defaults.environment_options.push(var("NEW", "x"));
    assert_eq!(
        game.apply(&defaults).environment_options,
        vec![var("FOO", "1"), var("BAR", "9"), var("NEW", "x")]
    );

    // Taking a default variable out for one game stores a removal.
    let mut wanted = defaults.clone();
    wanted.environment_options = vec![var("BAR", "2"), var("OWN", "y")];
    let o = GameSettingsOverrides::diff(&defaults, &wanted);
    assert_eq!(
        o.0["enviromentOptions"],
        serde_json::json!([
            {"key": "FOO", "iroriRemoved": true},
            {"key": "NEW", "iroriRemoved": true},
            {"key": "OWN", "value": "y"},
        ])
    );
    assert_eq!(o.apply(&defaults), wanted);
}

#[test]
fn merge_external_launch_options_populates_missing_and_preserves_user_overrides() {
    let mut ov = GameSettingsOverrides::default();
    let changed = ov.merge_external_launch_options(
        Some("--fullscreen --fps 60"),
        &[("FOO".into(), "1".into()), ("BAR".into(), "two".into())],
        &[("gamescope".into(), "-W 1920 --".into())],
        true,
        true,
    );
    assert!(changed);
    assert_eq!(
        ov.0["launcherArgs"],
        serde_json::json!("--fullscreen --fps 60")
    );
    assert_eq!(
        ov.0["enviromentOptions"],
        serde_json::json!([
            {"key": "FOO", "value": "1"},
            {"key": "BAR", "value": "two"},
        ])
    );
    assert_eq!(
        ov.0["wrapperOptions"],
        serde_json::json!([{"exe": "gamescope", "args": "-W 1920 --"}])
    );
    assert_eq!(ov.0["useGameMode"], serde_json::json!(true));
    assert_eq!(ov.0["showMangohud"], serde_json::json!(true));

    // Re-running with identical options is a no-op.
    assert!(!ov.merge_external_launch_options(
        Some("--fullscreen --fps 60"),
        &[("FOO".into(), "1".into())],
        &[("gamescope".into(), "-W 1920 --".into())],
        true,
        true,
    ));

    // Existing user overrides and `iroriRemoved` tombstones are preserved.
    let mut user = GameSettingsOverrides::default();
    user.set("launcherArgs", serde_json::json!("--my-arg"));
    user.set(
        "enviromentOptions",
        serde_json::json!([
            {"key": "FOO", "value": "custom"},
            {"key": "BLOCKED", "iroriRemoved": true},
        ]),
    );
    user.set("useGameMode", serde_json::json!(false));
    let merged = user.merge_external_launch_options(
        Some("--external-arg"),
        &[
            ("FOO".into(), "1".into()),
            ("BLOCKED".into(), "1".into()),
            ("NEW_VAR".into(), "ok".into()),
        ],
        &[],
        true,
        false,
    );
    assert!(merged);
    assert_eq!(user.0["launcherArgs"], serde_json::json!("--my-arg"));
    assert_eq!(user.0["useGameMode"], serde_json::json!(false));
    assert_eq!(
        user.0["enviromentOptions"],
        serde_json::json!([
            {"key": "FOO", "value": "custom"},
            {"key": "BLOCKED", "iroriRemoved": true},
            {"key": "NEW_VAR", "value": "ok"},
        ])
    );
}

#[test]
fn engine_options_merge_option_by_option() {
    let mut defaults = GameSettings::default();
    let options = |pairs: &[(&str, Value)]| -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    };
    defaults.engine_options.insert(
        "retroarch".into(),
        options(&[
            ("vsync", Value::Bool(true)),
            ("show_fps", Value::Bool(true)),
        ]),
    );
    let mut game = GameSettingsOverrides::default();
    game.set(
        "iroriEngineOptions",
        serde_json::json!({"retroarch": {"vsync": false}, "dolphin": {"fullscreen": false}}),
    );
    let effective = game.apply(&defaults);
    let ra = &effective.engine_options["retroarch"];
    assert_eq!(ra["vsync"], Value::Bool(false));
    assert_eq!(ra["show_fps"], Value::Bool(true));
    assert_eq!(
        effective.engine_options["dolphin"]["fullscreen"],
        Value::Bool(false)
    );
}

#[test]
fn heroic_global_config_parses() {
    let json = r#"{
        "autoInstallDxvk": true, "enviromentOptions": [{"key":"A","value":"1"}],
        "wineVersion": {"bin":"/usr/bin/wine","name":"wine","type":"wine","wineserver":"/usr/bin/wineserver"},
        "steamRuntime": false, "DXVKFpsCap": "60", "disableUMU": false,
        "defaultInstallPath": "/games", "libraryTopSection": "disabled", "maxWorkers": 0
    }"#;
    let s: AppSettings = serde_json::from_str(json).unwrap();
    assert_eq!(s.game.environment_options[0].key, "A");
    assert_eq!(s.game.steam_runtime, None);
    assert_eq!(s.game.dxvk_fps_cap, "60");
    assert_eq!(s.default_install_path, "/games");
    assert_eq!(s.library_top_section, LibraryTopSection::Disabled);
    let back = serde_json::to_value(&s).unwrap();
    assert_eq!(back["steamRuntime"], Value::Bool(false));
    assert_eq!(back["enviromentOptions"][0]["value"], "1");
}

#[test]
fn web_download_prefs_default_round_trip_and_folder_fallbacks() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.web_downloads, WebDownloadPrefs::default());
    assert_eq!(app.web_downloads.default_folder, "");
    assert_eq!(app.web_downloads.max_concurrent, 5);
    assert_eq!(app.web_downloads.clamped_max_concurrent(), 5);
    assert!(app.web_downloads.auto_extract);
    assert!(!app.web_downloads.delete_archive_after_extract);
    assert!(app.web_downloads.auto_add_to_library);
    assert!(!app.web_downloads.bittorrent, "BitTorrent must be opt-in");
    assert_eq!(app.web_downloads.aria2_path, "");

    let custom: AppSettings = serde_json::from_str(
        r#"{
            "iroriWebDownloads": {
                "defaultFolder": "/downloads/custom",
                "maxConcurrent": 99,
                "autoExtract": false,
                "deleteArchiveAfterExtract": true,
                "autoAddToLibrary": false,
                "bittorrent": true,
                "aria2Path": "/usr/local/bin/aria2c"
            }
        }"#,
    )
    .unwrap();
    assert_eq!(custom.web_downloads.default_folder, "/downloads/custom");
    assert_eq!(custom.web_downloads.max_concurrent, 99);
    assert_eq!(custom.web_downloads.clamped_max_concurrent(), 5);
    assert!(!custom.web_downloads.auto_extract);
    assert!(custom.web_downloads.delete_archive_after_extract);
    assert!(!custom.web_downloads.auto_add_to_library);
    assert!(custom.web_downloads.bittorrent);
    assert_eq!(custom.web_downloads.aria2_path, "/usr/local/bin/aria2c");

    let zero: WebDownloadPrefs = serde_json::from_str(r#"{"maxConcurrent": 0}"#).unwrap();
    assert_eq!(zero.clamped_max_concurrent(), 5);

    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(
        json["iroriWebDownloads"]["defaultFolder"],
        "/downloads/custom"
    );
    assert_eq!(json["iroriWebDownloads"]["maxConcurrent"], 99);
    assert_eq!(json["iroriWebDownloads"]["autoExtract"], false);
    assert_eq!(json["iroriWebDownloads"]["deleteArchiveAfterExtract"], true);
    assert_eq!(json["iroriWebDownloads"]["autoAddToLibrary"], false);
    assert_eq!(json["iroriWebDownloads"]["bittorrent"], true);
    assert_eq!(
        json["iroriWebDownloads"]["aria2Path"],
        "/usr/local/bin/aria2c"
    );
    let back: AppSettings = serde_json::from_value(json).unwrap();
    assert_eq!(back.web_downloads, custom.web_downloads);

    // Default folder resolution precedence:
    // configured -> portable/Downloads -> os_downloads/Irori -> home/Downloads/Irori -> default_install_path.
    assert_eq!(
        resolve_web_download_folder_with(
            "/explicit",
            Some(PathBuf::from("/portable")),
            Some(PathBuf::from("/os-dl")),
            Some(PathBuf::from("/home/u")),
            "/games",
        ),
        PathBuf::from("/explicit")
    );
    assert_eq!(
        resolve_web_download_folder_with(
            "",
            Some(PathBuf::from("/portable")),
            Some(PathBuf::from("/os-dl")),
            Some(PathBuf::from("/home/u")),
            "/games",
        ),
        PathBuf::from("/portable/Downloads")
    );
    assert_eq!(
        resolve_web_download_folder_with(
            "",
            None,
            Some(PathBuf::from("/os-dl")),
            Some(PathBuf::from("/home/u")),
            "/games",
        ),
        PathBuf::from("/os-dl/Irori")
    );
    assert_eq!(
        resolve_web_download_folder_with("", None, None, Some(PathBuf::from("/home/u")), "/games",),
        PathBuf::from("/home/u/Downloads/Irori")
    );
    assert_eq!(
        resolve_web_download_folder_with("", None, None, None, "/games"),
        PathBuf::from("/games")
    );
}

#[test]
fn list_columns_defaults_and_round_trip() {
    let cols = ListColumns::default();
    assert!(cols.store);
    assert!(!cols.size);
    assert!(cols.playtime);
    assert!(cols.last_played);
    assert!(cols.status);
    assert_eq!(cols.compat, cfg!(target_os = "linux"));
    assert!(!cols.score);
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.library_list_columns, cols);
    assert_eq!(ui.cover_compat_badges, cfg!(target_os = "linux"));
    let custom = UiPrefs {
        cover_compat_badges: !cfg!(target_os = "linux"),
        library_list_columns: ListColumns {
            store: false,
            size: true,
            playtime: false,
            last_played: true,
            status: false,
            compat: true,
            score: true,
        },
        ..UiPrefs::default()
    };
    let value = serde_json::to_value(&custom).unwrap();
    assert_eq!(value["libraryListColumns"]["size"], Value::Bool(true));
    assert_eq!(value["libraryListColumns"]["store"], Value::Bool(false));
    assert_eq!(value["libraryListColumns"]["compat"], Value::Bool(true));
    assert_eq!(value["libraryListColumns"]["score"], Value::Bool(true));
    assert_eq!(
        value["coverCompatBadges"],
        Value::Bool(!cfg!(target_os = "linux"))
    );
    let back: UiPrefs = serde_json::from_value(value).unwrap();
    assert_eq!(back.library_list_columns, custom.library_list_columns);
    assert_eq!(back.cover_compat_badges, custom.cover_compat_badges);
}

#[test]
fn list_row_size_defaults_round_trips_and_falls_back_on_unknown() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.library_list_row_size, ListRowSize::Medium);
    let ui: UiPrefs = serde_json::from_str(r#"{"libraryListRowSize":"compact"}"#).unwrap();
    assert_eq!(ui.library_list_row_size, ListRowSize::Compact);
    let ui: UiPrefs = serde_json::from_str(r#"{"libraryListRowSize":"large"}"#).unwrap();
    assert_eq!(ui.library_list_row_size, ListRowSize::Large);
    let value = serde_json::to_value(&ui).unwrap();
    assert_eq!(value["libraryListRowSize"], Value::String("large".into()));
    let unknown: UiPrefs = serde_json::from_str(r#"{"libraryListRowSize":"giant"}"#).unwrap();
    assert_eq!(unknown.library_list_row_size, ListRowSize::Medium);
}

#[test]
fn hover_caption_defaults_and_round_trip() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.library_focus_cover_caption, None);
    assert_eq!(ui.focus_cover_caption(), CoverCaption::Full);

    let custom = UiPrefs {
        cover_caption: CoverCaption::Hover,
        library_focus_cover_caption: Some(CoverCaption::Title),
        ..UiPrefs::default()
    };
    assert_eq!(custom.focus_cover_caption(), CoverCaption::Title);
    let value = serde_json::to_value(&custom).unwrap();
    assert_eq!(value["coverCaption"], Value::String("hover".into()));
    assert_eq!(
        value["libraryFocusCoverCaption"],
        Value::String("title".into())
    );
    let back: UiPrefs = serde_json::from_value(value).unwrap();
    assert_eq!(back.cover_caption, CoverCaption::Hover);
    assert_eq!(back.library_focus_cover_caption, Some(CoverCaption::Title));
}

#[test]
fn cover_playtime_defaults_true_and_round_trips() {
    assert!(UiPrefs::default().cover_playtime);
    let from_empty: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(from_empty.cover_playtime);

    let off = UiPrefs {
        cover_playtime: false,
        ..UiPrefs::default()
    };
    let value = serde_json::to_value(&off).unwrap();
    assert_eq!(value["coverPlaytime"], Value::Bool(false));
    let back: UiPrefs = serde_json::from_value(value).unwrap();
    assert!(!back.cover_playtime);

    let on: UiPrefs = serde_json::from_str(r#"{"coverPlaytime":true}"#).unwrap();
    assert!(on.cover_playtime);
}

#[test]
fn tray_icon_mode_maps_cleanly_to_persisted_flags() {
    use irori_core::HostPlatform;

    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!app.no_tray_icon);
    assert!(!app.dark_tray_icon);
    assert!(!app.generic_tray_icon);
    assert_eq!(app.tray_icon_mode(), TrayIconMode::Show);

    // Round-trip every mode through AppSettings and JSON.
    let mut app = AppSettings::default();
    for (mode, expected) in [
        (TrayIconMode::Off, (true, false, false)),
        (TrayIconMode::Show, (false, false, false)),
        (TrayIconMode::Generic, (false, false, true)),
        (TrayIconMode::Silhouette, (false, true, false)),
    ] {
        app.set_tray_icon_mode(mode);
        assert_eq!(
            (app.no_tray_icon, app.dark_tray_icon, app.generic_tray_icon),
            expected
        );
        let json = serde_json::to_value(&app).unwrap();
        assert_eq!(json["noTrayIcon"], Value::Bool(expected.0));
        assert_eq!(json["darkTrayIcon"], Value::Bool(expected.1));
        assert_eq!(json["iroriGenericTrayIcon"], Value::Bool(expected.2));
        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(
            TrayIconMode::from_flags(
                back.no_tray_icon,
                back.dark_tray_icon,
                back.generic_tray_icon,
                HostPlatform::Linux,
            ),
            mode
        );
    }

    // Legacy configs with both dark + generic resolve to Generic on Linux and
    // fall back to Silhouette on macOS/Windows where freedesktop generic icons
    // do not exist.
    assert_eq!(
        TrayIconMode::from_flags(false, true, true, HostPlatform::Linux),
        TrayIconMode::Generic
    );
    assert_eq!(
        TrayIconMode::from_flags(false, true, true, HostPlatform::Mac),
        TrayIconMode::Silhouette
    );
    assert_eq!(
        TrayIconMode::from_flags(false, false, true, HostPlatform::Windows),
        TrayIconMode::Show
    );
    assert_eq!(
        TrayIconMode::from_flags(true, true, true, HostPlatform::Linux),
        TrayIconMode::Off
    );
}

#[test]
fn recomp_store_prefs_defaults_and_round_trip() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.recomps, RecompStorePrefs::default());
    assert_eq!(ui.recomps.layout, RecompLayout::Grid);
    assert_eq!(ui.recomps.sort, RecompSortPref::Popular);
    assert!(!ui.recomps.native_only);
    assert!(!ui.recomps.hide_installed);
    assert!(!ui.recomps.consoles_only);
    assert!(!ui.recomps.steam_deck_only);
    assert!(ui.recomps.favorites.is_empty());

    let custom = UiPrefs {
        recomps: RecompStorePrefs {
            layout: RecompLayout::Wide,
            sort: RecompSortPref::Downloads,
            native_only: true,
            hide_installed: true,
            consoles_only: true,
            steam_deck_only: true,
            favorites: vec!["shipwright".into(), "openmw".into()],
        },
        ..UiPrefs::default()
    };
    let value = serde_json::to_value(&custom).unwrap();
    assert_eq!(value["recomps"]["layout"], Value::String("wide".into()));
    assert_eq!(value["recomps"]["sort"], Value::String("downloads".into()));
    assert_eq!(value["recomps"]["nativeOnly"], Value::Bool(true));
    assert_eq!(value["recomps"]["hideInstalled"], Value::Bool(true));
    assert_eq!(value["recomps"]["consolesOnly"], Value::Bool(true));
    assert_eq!(value["recomps"]["steamDeckOnly"], Value::Bool(true));
    assert_eq!(
        value["recomps"]["favorites"],
        serde_json::json!(["shipwright", "openmw"])
    );
    let back: UiPrefs = serde_json::from_value(value).unwrap();
    assert_eq!(back.recomps, custom.recomps);

    let unknown: UiPrefs = serde_json::from_str(
        r#"{"recomps":{"layout":"carousel","sort":"magic","consolesOnly":true}}"#,
    )
    .unwrap();
    assert_eq!(unknown.recomps.layout, RecompLayout::Grid);
    assert_eq!(unknown.recomps.sort, RecompSortPref::Popular);
    assert!(unknown.recomps.consoles_only);
}

#[test]
fn overlay_chord_remapping_swaps_clears_and_round_trips() {
    let mut prefs = OverlayPrefs::default();
    assert_eq!(
        prefs.chord_button(OverlayChordAction::Screenshot),
        Some("right_shoulder")
    );
    assert_eq!(prefs.chord_button(OverlayChordAction::Clip), Some("west"));
    assert_eq!(
        prefs.chord_button(OverlayChordAction::Moment),
        Some("north")
    );
    assert_eq!(
        prefs.volume_chord_mode(),
        Some(VolumeChordMode::DPadVertical)
    );
    assert!(prefs.chords.is_empty());

    // Assigning Screenshot to Clip's button swaps cleanly.
    prefs.set_chord_button(OverlayChordAction::Screenshot, Some("west"));
    assert_eq!(
        prefs.chord_button(OverlayChordAction::Screenshot),
        Some("west")
    );
    assert_eq!(
        prefs.chord_button(OverlayChordAction::Clip),
        Some("right_shoulder")
    );

    // Turning Screenshot off syncs the legacy flag and remembers no phantom chord.
    prefs.set_chord_button(OverlayChordAction::Screenshot, None);
    assert!(!prefs.screenshot_chord);
    assert_eq!(prefs.chord_button(OverlayChordAction::Screenshot), None);

    // Turning Volume to Shoulders clears conflicting shoulder chords (Clip had right_shoulder).
    prefs.set_volume_chord_mode(Some(VolumeChordMode::Shoulders));
    assert_eq!(prefs.volume_chord_mode(), Some(VolumeChordMode::Shoulders));
    assert_eq!(prefs.chord_button(OverlayChordAction::Clip), None);

    // Turning Volume off syncs legacy volume_chords flag.
    prefs.set_volume_chord_mode(None);
    assert!(!prefs.volume_chords);
    assert_eq!(prefs.volume_chord_mode(), None);

    // JSON round-trip preserves custom chords cleanly.
    prefs.set_chord_button(OverlayChordAction::Moment, Some("left_shoulder"));
    let json = serde_json::to_string(&prefs).unwrap();
    let back: OverlayPrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(back, prefs);
}

#[test]
fn store_priority_defaults_migrates_primary_store_and_stays_in_sync() {
    // Default uses Runner::ALL and reports no custom priority.
    let mut ui = UiPrefs::default();
    assert!(!ui.has_custom_store_priority());
    assert_eq!(ui.effective_store_priority(), Runner::ALL.to_vec());

    // Legacy config with primaryStore only migrates it to index 0.
    let legacy: UiPrefs = serde_json::from_str(r#"{"primaryStore":"steam"}"#).unwrap();
    assert!(legacy.store_priority.is_empty());
    assert_eq!(legacy.primary_store, Some(Runner::Steam));
    assert!(legacy.has_custom_store_priority());
    let migrated = legacy.effective_store_priority();
    assert_eq!(migrated.len(), Runner::ALL.len());
    assert_eq!(migrated[0], Runner::Steam);
    assert_eq!(migrated[1], Runner::Legendary);
    assert_eq!(migrated[2], Runner::Gog);

    // Partial storePriority missing primary_store puts primary_store at index 0
    // and appends remaining runners in Runner::ALL order without duplicates.
    let mixed: UiPrefs =
        serde_json::from_str(r#"{"primaryStore":"nile","storePriority":["steam","gog","steam"]}"#)
            .unwrap();
    let order = mixed.effective_store_priority();
    assert_eq!(order.len(), Runner::ALL.len());
    assert_eq!(
        &order[..4],
        &[Runner::Nile, Runner::Steam, Runner::Gog, Runner::Legendary]
    );

    // set_store_priority normalises order and keeps legacy primary_store at index 0.
    ui.set_store_priority(vec![Runner::Gog, Runner::Steam]);
    assert!(ui.has_custom_store_priority());
    assert_eq!(ui.primary_store, Some(Runner::Gog));
    assert_eq!(
        &ui.store_priority[..3],
        &[Runner::Gog, Runner::Steam, Runner::Legendary]
    );

    // JSON round-trip uses camelCase `storePriority`.
    let json = serde_json::to_value(&ui).unwrap();
    assert_eq!(json["primaryStore"], "gog");
    assert_eq!(json["storePriority"][0], "gog");
    assert_eq!(json["storePriority"][1], "steam");
    assert_eq!(json["storePriority"][2], "legendary");
    let reloaded: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(reloaded, ui);

    // Reordering via set_store_priority updates primary_store to index 0.
    ui.set_store_priority(vec![Runner::Steam, Runner::Gog]);
    assert_eq!(ui.primary_store, Some(Runner::Steam));
    assert_eq!(ui.store_priority[0], Runner::Steam);
    assert_eq!(ui.store_priority[1], Runner::Gog);

    // Setting back to Runner::ALL or calling reset_store_priority clears custom state.
    ui.set_store_priority(Runner::ALL.to_vec());
    assert!(!ui.has_custom_store_priority());
    assert_eq!(ui.primary_store, None);
    assert!(ui.store_priority.is_empty());
    assert_eq!(ui.effective_store_priority(), Runner::ALL.to_vec());

    ui.set_store_priority(vec![Runner::Gog]);
    assert!(ui.has_custom_store_priority());
    ui.reset_store_priority();
    assert!(!ui.has_custom_store_priority());
    assert_eq!(ui.primary_store, None);
    assert!(ui.store_priority.is_empty());
}

#[test]
fn mac_steam_bottle_defaults_and_round_trips() {
    let default_app = AppSettings::default();
    assert_eq!(default_app.mac_steam_bottle, None);
    let default_json = serde_json::to_value(&default_app).unwrap();
    assert!(default_json.get("iroriMacSteamBottle").is_none());

    let legacy: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.mac_steam_bottle, None);

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::CrossOver,
        bottle_name: Some("Steam".into()),
        prefix_path: PathBuf::from(
            "/Users/test/Library/Application Support/CrossOver/Bottles/Steam",
        ),
        wine_bin: Some(PathBuf::from(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
        )),
        enabled: true,
    };
    assert!(cfg.is_active());
    assert_eq!(cfg.display_label(), "Steam");

    let app = AppSettings {
        mac_steam_bottle: Some(cfg.clone()),
        ..AppSettings::default()
    };
    let json = serde_json::to_value(&app).unwrap();
    assert_eq!(json["iroriMacSteamBottle"]["kind"], "crossOver");
    assert_eq!(json["iroriMacSteamBottle"]["bottleName"], "Steam");
    assert_eq!(
        json["iroriMacSteamBottle"]["prefixPath"],
        "/Users/test/Library/Application Support/CrossOver/Bottles/Steam"
    );
    assert_eq!(json["iroriMacSteamBottle"]["enabled"], true);

    let back: AppSettings = serde_json::from_value(json).unwrap();
    assert_eq!(back.mac_steam_bottle, Some(cfg));

    // Accepts lowercase alias "crossover" as well.
    let alias: MacSteamBottleConfig =
        serde_json::from_str(r#"{"kind":"crossover","prefixPath":"/tmp/b","enabled":false}"#)
            .unwrap();
    assert_eq!(alias.kind, MacSteamBottleKind::CrossOver);
    assert!(!alias.is_active());
    assert_eq!(alias.display_label(), "b");
}

#[test]
fn firewall_mode_defaults_and_round_trips() {
    let app: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.firewall_mode, FirewallMode::Persistent);

    let json = serde_json::to_value(&app).unwrap();
    assert_eq!(
        json["iroriFirewallMode"],
        Value::String("persistent".into())
    );

    let persistent: FirewallMode = serde_json::from_str(r#""persistent""#).unwrap();
    assert_eq!(persistent, FirewallMode::Persistent);
    let temporary: FirewallMode = serde_json::from_str(r#""temporary""#).unwrap();
    assert_eq!(temporary, FirewallMode::Temporary);

    let custom: AppSettings = serde_json::from_str(r#"{"iroriFirewallMode":"temporary"}"#).unwrap();
    assert_eq!(custom.firewall_mode, FirewallMode::Temporary);
    let custom_json = serde_json::to_value(&custom).unwrap();
    assert_eq!(
        custom_json["iroriFirewallMode"],
        Value::String("temporary".into())
    );
    let back: AppSettings = serde_json::from_value(custom_json).unwrap();
    assert_eq!(back.firewall_mode, FirewallMode::Temporary);
}

#[test]
fn store_sandbox_defaults_round_trip_and_tolerate_unknown_stores() {
    let mut app: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(app.store_sandbox.is_empty());
    assert_eq!(
        app.store_sandbox_for(&Runner::Gog),
        SandboxSettings::default()
    );

    app.game.sandbox = SandboxSettings {
        no_network: true,
        no_home: false,
    };
    assert_eq!(app.store_sandbox_for(&Runner::Gog), app.game.sandbox);

    let parsed: AppSettings = serde_json::from_str(
        r#"{
            "iroriSandbox": {"noNetwork": true, "noHome": false},
            "iroriStoreSandbox": {
                "gog": {"noNetwork": false, "noHome": true},
                "futureStore": {"noNetwork": true, "noHome": true}
            }
        }"#,
    )
    .unwrap();
    assert_eq!(
        parsed.store_sandbox_for(&Runner::Gog),
        SandboxSettings {
            no_network: false,
            no_home: true,
        }
    );
    assert_eq!(
        parsed.store_sandbox_for(&Runner::Legendary),
        SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );
    assert_eq!(
        parsed.store_sandbox.get("futureStore").copied(),
        Some(SandboxSettings {
            no_network: true,
            no_home: true,
        })
    );

    let serialized = serde_json::to_value(&parsed).unwrap();
    assert_eq!(serialized["iroriStoreSandbox"]["gog"]["noNetwork"], false);
    assert_eq!(serialized["iroriStoreSandbox"]["gog"]["noHome"], true);
    assert_eq!(
        serialized["iroriStoreSandbox"]["futureStore"]["noNetwork"],
        true
    );
    let back: AppSettings = serde_json::from_value(serialized).unwrap();
    assert_eq!(back.store_sandbox, parsed.store_sandbox);
}

#[test]
fn irori_sandbox_overrides_merge_per_leaf_and_preserve_inherited_flags() {
    let defaults = GameSettings {
        sandbox: SandboxSettings {
            no_network: true,
            no_home: true,
        },
        ..GameSettings::default()
    };

    // Overriding only `noHome = false` stores a sparse leaf override.
    let mut effective = defaults.clone();
    effective.sandbox.no_home = false;
    let diff = GameSettingsOverrides::diff(&defaults, &effective);
    assert_eq!(
        diff.0.get("iroriSandbox"),
        Some(&serde_json::json!({"noHome": false}))
    );

    // Applying the sparse override preserves inherited `noNetwork = true`.
    let applied = diff.apply(&defaults);
    assert_eq!(
        applied.sandbox,
        SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );

    // Later changing global default `noNetwork = false` propagates to the game
    // because only `noHome` was overridden.
    let mut updated_defaults = defaults.clone();
    updated_defaults.sandbox.no_network = false;
    assert_eq!(
        diff.apply(&updated_defaults).sandbox,
        SandboxSettings {
            no_network: false,
            no_home: false,
        }
    );

    // Setting `noHome` back to the default drops the override completely.
    assert_eq!(
        GameSettingsOverrides::override_value(
            &defaults,
            "iroriSandbox",
            serde_json::json!({"noNetwork": true, "noHome": true}),
        ),
        None
    );

    // Legacy whole-object overrides saved by older versions still apply cleanly.
    let mut legacy = GameSettingsOverrides::default();
    legacy.set(
        "iroriSandbox",
        serde_json::json!({"noNetwork": true, "noHome": false}),
    );
    assert_eq!(
        legacy.apply(&defaults).sandbox,
        SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );
}

#[test]
fn shortcut_icon_from_exe_defaults_to_true_and_respects_explicit_false() {
    assert!(AppSettings::default().shortcut_icon_from_exe);
    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(from_empty.shortcut_icon_from_exe);
    let disabled: AppSettings =
        serde_json::from_str(r#"{"iroriShortcutIconFromExe": false}"#).unwrap();
    assert!(!disabled.shortcut_icon_from_exe);
}

#[test]
fn notification_time_defaults_to_fifteen_seconds_and_reads_leniently() {
    use std::time::Duration;

    let read = |json: &str| serde_json::from_str::<AppSettings>(json).map(|a| a.notification_time);
    assert_eq!(read("{}").ok(), Some(NotificationTime::Seconds15));
    assert_eq!(
        read(r#"{"iroriNotificationTime": "dismiss"}"#).ok(),
        Some(NotificationTime::UntilDismissed)
    );
    assert_eq!(
        read(r#"{"iroriNotificationTime": "10"}"#).ok(),
        Some(NotificationTime::Seconds10)
    );
    assert_eq!(
        read(r#"{"iroriNotificationTime": "45"}"#).ok(),
        Some(NotificationTime::Seconds15),
        "a value from a newer Irori"
    );
    assert_eq!(
        read(r#"{"iroriNotificationTime": 20}"#).ok(),
        Some(NotificationTime::Seconds15),
        "a hand-written number"
    );
    assert_eq!(
        serde_json::to_value(NotificationTime::Seconds30).ok(),
        Some(Value::from("30"))
    );

    assert_eq!(NotificationTime::Desktop.duration(), None);
    assert_eq!(
        NotificationTime::Seconds15.duration(),
        Some(Duration::from_secs(15))
    );
    assert_eq!(
        NotificationTime::UntilDismissed.duration(),
        Some(Duration::ZERO)
    );
}

#[test]
fn romm_settings_default_round_trip_and_resolve_download_folder() {
    let default_app = AppSettings::default();
    assert!(!default_app.romm, "RomM must be opt-in");
    assert!(default_app.romm_download_folder.is_empty());

    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!from_empty.romm);
    assert!(from_empty.romm_download_folder.is_empty());

    let configured: AppSettings =
        serde_json::from_str(r#"{"iroriRomm": true, "iroriRommDownloadFolder": "/srv/roms/romm"}"#)
            .unwrap();
    assert!(configured.romm);
    assert_eq!(configured.romm_download_folder, "/srv/roms/romm");
    let json = serde_json::to_value(&configured).unwrap();
    assert_eq!(json["iroriRomm"], Value::Bool(true));
    assert_eq!(
        json["iroriRommDownloadFolder"],
        Value::String("/srv/roms/romm".into())
    );
    let back: AppSettings = serde_json::from_value(json).unwrap();
    assert_eq!(back.romm, configured.romm);
    assert_eq!(back.romm_download_folder, configured.romm_download_folder);

    // Resolution order: romm_download_folder -> first non-empty rom_folders -> <default_install_path>/ROMs.
    let mut app = AppSettings {
        default_install_path: "/games/irori".into(),
        rom_folders: vec!["   ".into(), "/mnt/sd/ROMs".into(), "/mnt/hdd/ROMs".into()],
        romm_download_folder: " /custom/romm ".into(),
        ..AppSettings::default()
    };
    assert_eq!(
        app.effective_romm_download_folder(),
        PathBuf::from("/custom/romm")
    );

    app.romm_download_folder = "   ".into();
    assert_eq!(
        app.effective_romm_download_folder(),
        PathBuf::from("/mnt/sd/ROMs")
    );

    app.rom_folders = vec!["".into(), "  ".into()];
    assert_eq!(
        app.effective_romm_download_folder(),
        PathBuf::from("/games/irori/ROMs")
    );

    // Leading `~` expands through `irori_core::paths::expand_home`.
    app.romm_download_folder = "~/ROMs/RomM".into();
    assert_eq!(
        app.effective_romm_download_folder(),
        irori_core::paths::expand_home("~/ROMs/RomM")
    );
    app.romm_download_folder.clear();
    app.rom_folders = vec!["~/Emulation/roms".into()];
    assert_eq!(
        app.effective_romm_download_folder(),
        irori_core::paths::expand_home("~/Emulation/roms")
    );
    app.rom_folders.clear();
    app.default_install_path = "~/Games/Irori".into();
    assert_eq!(
        app.effective_romm_download_folder(),
        irori_core::paths::expand_home("~/Games/Irori").join("ROMs")
    );
}

#[test]
fn aurelia_steam_mode_round_trips_and_overrides() {
    let defaults = GameSettings::default();
    assert_eq!(defaults.aurelia_steam_mode, AureliaSteamMode::Auto);

    let parsed: GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(parsed.aurelia_steam_mode, AureliaSteamMode::Auto);

    for (raw, expected) in [
        ("auto", AureliaSteamMode::Auto),
        ("host", AureliaSteamMode::Host),
        ("none", AureliaSteamMode::None),
        ("wine", AureliaSteamMode::Wine),
    ] {
        let mut ov = GameSettingsOverrides::default();
        ov.set("iroriAureliaSteamMode", serde_json::json!(raw));
        let effective = ov.apply(&defaults);
        assert_eq!(effective.aurelia_steam_mode, expected);
        let serialized = serde_json::to_value(&effective).unwrap();
        assert_eq!(serialized["iroriAureliaSteamMode"], serde_json::json!(raw));
    }
}

#[test]
fn gog_launch_mode_and_global_toggle_round_trip() {
    let defaults = GameSettings::default();
    assert_eq!(defaults.gog_launch_mode, GogLaunchMode::Auto);

    let parsed: GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(parsed.gog_launch_mode, GogLaunchMode::Auto);

    for (raw, expected) in [
        ("auto", GogLaunchMode::Auto),
        ("direct", GogLaunchMode::Direct),
        ("galaxy", GogLaunchMode::Galaxy),
    ] {
        let mut ov = GameSettingsOverrides::default();
        ov.set("iroriGogLaunchMode", serde_json::json!(raw));
        let effective = ov.apply(&defaults);
        assert_eq!(effective.gog_launch_mode, expected);
        let serialized = serde_json::to_value(&effective).unwrap();
        assert_eq!(serialized["iroriGogLaunchMode"], serde_json::json!(raw));
    }

    let app_default = AppSettings::default();
    assert!(!app_default.gog_launch_via_galaxy);
    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!from_empty.gog_launch_via_galaxy);
    let enabled: AppSettings =
        serde_json::from_str(r#"{"iroriGogLaunchViaGalaxy": true}"#).unwrap();
    assert!(enabled.gog_launch_via_galaxy);
    let json = serde_json::to_value(&enabled).unwrap();
    assert_eq!(json["iroriGogLaunchViaGalaxy"], Value::Bool(true));
}

#[test]
fn ra_game_id_and_suppress_emulator_ra_osd_round_trip() {
    let defaults = GameSettings::default();
    assert_eq!(defaults.ra_game_id, None);
    let parsed: GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(parsed.ra_game_id, None);

    let mut ov = GameSettingsOverrides::default();
    assert_eq!(ov.ra_game_id(), None);
    ov.set_ra_game_id(Some(0));
    assert_eq!(ov.ra_game_id(), None);
    assert!(!ov.is_overridden(RA_GAME_ID_KEY));

    ov.set_ra_game_id(Some(14402));
    assert_eq!(ov.ra_game_id(), Some(14402));
    let effective = ov.apply(&defaults);
    assert_eq!(effective.ra_game_id, Some(14402));
    let serialized = serde_json::to_value(&effective).unwrap();
    assert_eq!(serialized[RA_GAME_ID_KEY], serde_json::json!(14402));
    let diff = GameSettingsOverrides::diff(&defaults, &effective);
    assert_eq!(diff.ra_game_id(), Some(14402));

    ov.set_ra_game_id(None);
    assert_eq!(ov.ra_game_id(), None);
    assert_eq!(ov.apply(&defaults).ra_game_id, None);

    let app_default = AppSettings::default();
    assert!(!app_default.suppress_emulator_ra_osd);
    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!from_empty.suppress_emulator_ra_osd);
    let enabled: AppSettings =
        serde_json::from_str(r#"{"iroriSuppressEmulatorRaOsd": true}"#).unwrap();
    assert!(enabled.suppress_emulator_ra_osd);
    let json = serde_json::to_value(&enabled).unwrap();
    assert_eq!(json["iroriSuppressEmulatorRaOsd"], Value::Bool(true));
}

#[test]
fn default_folders_use_portable_root_when_present() {
    let home = std::path::Path::new("/home/user");
    let dl = std::path::PathBuf::from("/home/user/Downloads");
    let portable = std::path::PathBuf::from("/portable/Irori");

    let (games, extras) = super::app::types::default_folders_for(home, Some(dl.clone()), None);
    assert_eq!(games, home.join("Games").join("Irori"));
    assert_eq!(extras, dl.join("Irori"));

    let (p_games, p_extras) =
        super::app::types::default_folders_for(home, Some(dl), Some(portable.clone()));
    assert_eq!(p_games, portable.join("Games"));
    assert_eq!(p_extras, portable.join("Downloads"));
}

#[test]
fn overlay_toggle_trigger_defaults_round_trips_and_respects_steam_game_mode() {
    let default_overlay = OverlayPrefs::default();
    assert_eq!(default_overlay.toggle_trigger, OverlayToggleTrigger::Guide);
    assert_eq!(
        default_overlay.effective_toggle_trigger(false),
        OverlayToggleTrigger::Guide
    );
    assert_eq!(
        default_overlay.effective_toggle_trigger(true),
        OverlayToggleTrigger::SelectStart
    );

    // Existing configs without `toggleTrigger` deserialize cleanly to `Guide`.
    let legacy: OverlayPrefs = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
    assert_eq!(legacy.toggle_trigger, OverlayToggleTrigger::Guide);

    let select_start = OverlayPrefs {
        toggle_trigger: OverlayToggleTrigger::SelectStart,
        ..Default::default()
    };
    let json = serde_json::to_string(&select_start).unwrap();
    assert!(json.contains(r#""toggleTrigger":"selectStart""#));
    let decoded: OverlayPrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.toggle_trigger, OverlayToggleTrigger::SelectStart);
    assert_eq!(
        decoded.effective_toggle_trigger(false),
        OverlayToggleTrigger::SelectStart
    );
}

#[test]
fn sync_artwork_mode_defaults_round_trips_and_tolerates_unknown_values() {
    assert_eq!(SyncPrefs::default().artwork, SyncArtworkMode::LinksOnly);
    let legacy: SyncPrefs = serde_json::from_str(r#"{"mode":"folder"}"#).unwrap();
    assert_eq!(legacy.artwork, SyncArtworkMode::LinksOnly);

    for (raw, want) in [
        ("off", SyncArtworkMode::Off),
        ("links_only", SyncArtworkMode::LinksOnly),
        ("links_and_files", SyncArtworkMode::LinksAndFiles),
        ("future_mode", SyncArtworkMode::LinksOnly),
    ] {
        let parsed: SyncPrefs = serde_json::from_str(&format!(r#"{{"artwork":"{raw}"}}"#)).unwrap();
        assert_eq!(parsed.artwork, want, "{raw}");
    }

    let json = serde_json::to_value(SyncPrefs {
        artwork: SyncArtworkMode::LinksAndFiles,
        ..SyncPrefs::default()
    })
    .unwrap();
    assert_eq!(json["artwork"], "links_and_files");
}

#[test]
fn sync_game_settings_pref_defaults_true_and_round_trips() {
    assert!(SyncPrefs::default().game_settings);
    let legacy: SyncPrefs = serde_json::from_str(r#"{"mode":"folder"}"#).unwrap();
    assert!(legacy.game_settings);

    let disabled: SyncPrefs = serde_json::from_str(r#"{"gameSettings":false}"#).unwrap();
    assert!(!disabled.game_settings);
    let json = serde_json::to_value(&disabled).unwrap();
    assert_eq!(json["gameSettings"], Value::Bool(false));
}

#[test]
fn every_game_setting_key_is_classified_for_sync_without_overlap() {
    use std::collections::BTreeSet;

    let syncable: BTreeSet<&str> = SYNCABLE_GAME_SETTING_KEYS.iter().copied().collect();
    let local_only: BTreeSet<&str> = LOCAL_ONLY_GAME_SETTING_KEYS.iter().copied().collect();
    assert_eq!(
        syncable.len(),
        SYNCABLE_GAME_SETTING_KEYS.len(),
        "duplicate key in SYNCABLE_GAME_SETTING_KEYS"
    );
    assert_eq!(
        local_only.len(),
        LOCAL_ONLY_GAME_SETTING_KEYS.len(),
        "duplicate key in LOCAL_ONLY_GAME_SETTING_KEYS"
    );
    let overlap: Vec<&str> = syncable.intersection(&local_only).copied().collect();
    assert!(
        overlap.is_empty(),
        "overlap between syncable and local-only: {overlap:?}"
    );

    let serialized = serde_json::to_value(GameSettings::default()).unwrap();
    let obj = serialized.as_object().unwrap();
    let unclassified: Vec<&str> = obj
        .keys()
        .map(String::as_str)
        .filter(|k| !syncable.contains(k) && !local_only.contains(k))
        .collect();
    assert!(
        unclassified.is_empty(),
        "unclassified GameSettings keys (add to SYNCABLE_GAME_SETTING_KEYS or LOCAL_ONLY_GAME_SETTING_KEYS): {unclassified:?}"
    );
}

#[test]
fn sanitize_syncable_game_setting_drops_local_keys_and_host_path_env_vars() {
    assert!(sanitize_syncable_game_setting("winePrefix", &serde_json::json!("/pfx")).is_none());
    assert!(
        sanitize_syncable_game_setting("beforeLaunchScriptPath", &serde_json::json!("/a.sh"))
            .is_none()
    );
    assert_eq!(
        sanitize_syncable_game_setting("launcherArgs", &serde_json::json!("-dx11")),
        Some(serde_json::json!("-dx11"))
    );
    let envs = serde_json::json!([
        {"key": "PROTON_ENABLE_NVAPI", "value": "1"},
        {"key": "SDL_GAMECONTROLLERCONFIG_FILE", "value": "/home/alice/pad.txt"},
        {"key": "CUSTOM_DIR", "value": "C:\\Games\\Mod"},
        {"key": "HOME_TOOL", "value": "~/bin/tool"},
        {"key": "OLD_VAR", "iroriRemoved": true}
    ]);
    assert_eq!(
        sanitize_syncable_game_setting("enviromentOptions", &envs),
        Some(serde_json::json!([
            {"key": "PROTON_ENABLE_NVAPI", "value": "1"},
            {"key": "OLD_VAR", "iroriRemoved": true}
        ]))
    );
    let only_paths = serde_json::json!([
        {"key": "LOCAL_ONLY", "value": "/tmp/file"}
    ]);
    assert!(sanitize_syncable_game_setting("enviromentOptions", &only_paths).is_none());
}

#[test]
fn wine_dpi_defaults_zero_and_round_trips() {
    let defaults = GameSettings::default();
    assert_eq!(defaults.wine_dpi, 0);

    let legacy: GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.wine_dpi, 0);

    let configured: GameSettings = serde_json::from_str(r#"{"iroriWineDpi": 144}"#).unwrap();
    assert_eq!(configured.wine_dpi, 144);
    let json = serde_json::to_value(&configured).unwrap();
    assert_eq!(json["iroriWineDpi"], 144);

    let mut overrides = GameSettingsOverrides::default();
    overrides.set("iroriWineDpi", serde_json::json!(192));
    let merged = overrides.apply(&defaults);
    assert_eq!(merged.wine_dpi, 192);

    assert!(!is_syncable_game_setting_key("iroriWineDpi"));
    assert!(sanitize_syncable_game_setting("iroriWineDpi", &serde_json::json!(144)).is_none());
    let policy = setting_key_policy("iroriWineDpi");
    assert!(policy.wine_only);
    assert!(!policy.game_instance_only);
}

#[test]
fn battlenet_settings_default_and_round_trip() {
    let default_app = AppSettings::default();
    assert!(
        default_app.battlenet,
        "Battle.net defaults on so it appears in Add a store"
    );
    assert_eq!(default_app.battlenet_region, "us");
    assert!(
        !default_app.battlenet_services,
        "Battle.net login services must be opt-in"
    );

    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(from_empty.battlenet);
    assert_eq!(from_empty.battlenet_region, "us");
    assert!(!from_empty.battlenet_services);

    // Legacy configs saved before Battle.net became default-on carried
    // `"iroriBattlenet": false`; they must upgrade to enabled so Battle.net
    // surfaces in "Connect a store".
    let legacy: AppSettings = serde_json::from_str(r#"{"iroriBattlenet": false}"#).unwrap();
    assert!(
        legacy.battlenet,
        "legacy iroriBattlenet=false from pre-promotion configs must default on"
    );

    let disabled: AppSettings =
        serde_json::from_str(r#"{"iroriBattlenetEnabled": false}"#).unwrap();
    assert!(
        !disabled.battlenet,
        "explicit iroriBattlenetEnabled=false must stay disabled"
    );
    let disabled_json = serde_json::to_value(&disabled).unwrap();
    assert_eq!(disabled_json["iroriBattlenetEnabled"], Value::Bool(false));

    let configured: AppSettings = serde_json::from_str(
        r#"{"iroriBattlenetEnabled": true, "iroriBattlenetRegion": "eu", "iroriBattlenetServices": true}"#,
    )
    .unwrap();
    assert!(configured.battlenet);
    assert_eq!(configured.battlenet_region, "eu");
    assert!(configured.battlenet_services);

    let json = serde_json::to_value(&configured).unwrap();
    assert_eq!(json["iroriBattlenetEnabled"], Value::Bool(true));
    assert_eq!(json["iroriBattlenetRegion"], Value::String("eu".into()));
    assert_eq!(json["iroriBattlenetServices"], Value::Bool(true));

    let back: AppSettings = serde_json::from_value(json).unwrap();
    assert_eq!(back.battlenet, configured.battlenet);
    assert_eq!(back.battlenet_region, configured.battlenet_region);
    assert_eq!(back.battlenet_services, configured.battlenet_services);
}

#[test]
fn battlenet_friends_defaults_false_and_round_trips() {
    assert!(!AppSettings::default().battlenet_friends);
    let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(!from_empty.battlenet_friends);
    let on: AppSettings = serde_json::from_str(r#"{"iroriBattlenetFriends":true}"#).unwrap();
    assert!(on.battlenet_friends);
    let json = serde_json::to_value(&on).unwrap();
    assert_eq!(json["iroriBattlenetFriends"], Value::Bool(true));
    let back: AppSettings = serde_json::from_value(json).unwrap();
    assert!(back.battlenet_friends);
}

#[test]
fn app_settings_default_enables_auto_fill_artwork() {
    assert!(crate::AppSettings::default().auto_fill_artwork);
}
