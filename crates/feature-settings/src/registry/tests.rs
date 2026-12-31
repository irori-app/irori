use super::*;
use crate::value::get_path;
use irori_settings_schema::{AppSettings, GameSettings};
use irori_ui::i18n::LANGUAGES as UI_LANGUAGES;
use serde_json::Value;
use std::collections::HashSet;

#[test]
fn paths_are_unique() {
    let mut seen = HashSet::new();
    for f in FIELDS {
        assert!(seen.insert(f.path), "duplicate field {}", f.path);
    }
}

#[test]
fn every_value_field_exists_in_the_schema() {
    let app = serde_json::to_value(AppSettings::default()).unwrap();
    let game = serde_json::to_value(GameSettings::default()).unwrap();
    for f in FIELDS {
        if matches!(f.kind, FieldKind::Action(_)) {
            assert!(f.path.starts_with("action."), "{}", f.path);
            continue;
        }
        if matches!(f.kind, FieldKind::Panel(_)) {
            assert!(f.path.starts_with("panel."), "{}", f.path);
            continue;
        }
        assert!(!f.path.starts_with("panel.") && !f.path.starts_with("action."));
        // Secret fields backed by `irori-secrets` are intentionally omitted
        // from serialized `settings.json`.
        if matches!(f.path, "steamGridDbApiKey" | "githubApiToken") {
            assert!(
                get_path(&app, f.path).is_none(),
                "{} must stay out of serialized settings.json",
                f.path
            );
            continue;
        }
        let root = if f.scope == Scope::App { &app } else { &game };
        assert!(
            get_path(root, f.path).is_some(),
            "{} is not a settings key",
            f.path
        );
        // Game fields must also resolve in the flattened app settings
        // (game defaults are edited there).
        if f.scope != Scope::App {
            assert!(get_path(&app, f.path).is_some(), "{}", f.path);
        }
    }
}

#[test]
fn conditions_point_at_booleans() {
    let app = serde_json::to_value(AppSettings::default()).unwrap();
    for f in FIELDS {
        for c in f.requires {
            // Gamescope's switch stays unset until first used (`bool_at`).
            assert!(
                c.path == "gamescope.iroriEnabled"
                    || matches!(get_path(&app, c.path), Some(Value::Bool(_))),
                "{} requires non-boolean {}",
                f.path,
                c.path
            );
        }
    }
}

#[test]
fn game_sections_hold_only_game_fields() {
    for f in FIELDS {
        assert_eq!(f.section.is_game(), f.scope != Scope::App, "{}", f.path);
    }
}

#[test]
fn search_matches_labels_keywords_and_tags() {
    crate::i18n::register();
    let paths = |q: &str| search(q).map(|f| f.path).collect::<Vec<_>>();
    assert_eq!(
        paths("fsync"),
        if cfg!(target_os = "linux") {
            vec!["enableFsync"]
        } else {
            vec![]
        }
    );
    assert!(paths("TRAY").contains(&"exitToTray"));
    assert!(paths("epic").contains(&"downloadNoHttps"));
    assert!(paths("epic").contains(&"offlineMode"));
    // Every token must match.
    let fps = paths("gamescope fps");
    assert_eq!(
        fps.contains(&"gamescope.fpsLimiterNoFocus"),
        cfg!(target_os = "linux")
    );
    // `enableDXVKFpsLimit` is supported on Linux, macOS, and Windows (RTSS)
    // and carries the `gamescope`/`fps` keywords.
    assert!(fps.contains(&"enableDXVKFpsLimit"));
    assert!(paths("   ").is_empty());
    assert!(paths("no such setting").is_empty());
}

#[test]
fn search_finds_actions() {
    crate::i18n::register();
    assert!(search("reset").any(|f| f.path == "action.reset-settings"));
    assert!(search("cache").any(|f| f.path == "iroriArtCacheLimit"));
    assert!(search("clear cache").any(|f| f.path == "iroriArtCacheLimit"));
}

#[test]
fn scope_filters_per_game_items() {
    let target = find("targetExe").unwrap();
    assert!(target.applies_to_game(true));
    assert!(!target.applies_to_game(false));
    let esync = find("enableEsync").unwrap();
    assert!(esync.applies_to_game(false) && esync.applies_to_game(true));
    assert!(!find("exitToTray").unwrap().applies_to_game(true));
    assert_eq!(
        find("gamescope.fpsLimiter").unwrap().override_key(),
        "gamescope"
    );
}

#[test]
fn mac_options_show_on_macos_only() {
    let mac = cfg!(target_os = "macos");
    for path in [
        "iroriRetinaMode",
        "wineCrossoverBottle",
        "iroriCrossoverBottlesPath",
    ] {
        assert_eq!(find(path).unwrap().supported_on_host(), mac, "{path}");
    }
    assert!(
        !find("iroriCrossoverBottlesPath")
            .unwrap()
            .applies_to_game(true)
    );
    assert!(find("iroriRetinaMode").unwrap().applies_to_game(true));
}

#[test]
fn gpu_options_live_in_the_graphics_section() {
    for path in [
        "enableWineWayland",
        "enableHDR",
        "enableFSR",
        "maxSharpness",
        "iroriGpu",
        "nvidiaPrime",
        "iroriSmoothMotion",
        "iroriLsfg.enabled",
        "iroriLsfg.layer",
        "iroriLsfg.multiplier",
        "iroriLsfg.flowScale",
        "iroriLsfg.performanceMode",
        "iroriNvidiaReflex",
        "iroriDlssUpgrade",
        "iroriFsr4Upgrade",
        "iroriXessUpgrade",
        "iroriShaderCacheSize",
    ] {
        let f = find(path).unwrap_or_else(|| panic!("{path}"));
        assert_eq!(f.section, FieldSection::Gpu, "{path}");
        assert_eq!(f.scope, Scope::Shared, "{path}");
    }
    assert!(
        find("nvidiaPrime")
            .unwrap()
            .needs
            .contains(&Need::SeveralGpus)
    );
    assert_eq!(find("panel.artwork").unwrap().scope, Scope::GameOnly);
    assert_eq!(
        find("panel.artwork").unwrap().section,
        FieldSection::Artwork
    );
    let paths = |q: &str| search(q).map(|f| f.path).collect::<Vec<_>>();
    assert_eq!(
        paths("frame generation").contains(&"iroriLsfg.enabled"),
        cfg!(target_os = "linux")
    );
    assert_eq!(
        paths("frame generation").contains(&"iroriSmoothMotion"),
        cfg!(target_os = "linux")
    );
    assert_eq!(
        paths("lossless").contains(&"iroriLsfg.multiplier"),
        cfg!(target_os = "linux")
    );
    // Each system shows one of the two card choosers.
    assert!(find("iroriGpu").unwrap().matches("graphics card"));
    let windows = find("iroriWindowsGpu").unwrap();
    assert!(windows.matches("graphics card") && windows.matches("high performance"));
    assert_eq!(
        paths("graphics card").contains(&"iroriWindowsGpu"),
        cfg!(windows)
    );
    assert_eq!(windows.section, FieldSection::Launch);
    assert_eq!(windows.scope, Scope::Shared);
    assert_eq!(windows.supported_on_host(), cfg!(windows));
    assert_eq!(
        find("iroriGpu").unwrap().supported_on_host(),
        !cfg!(windows)
    );
    assert!(!windows.applies_to_steam());
    assert!(paths("steamgriddb").contains(&"panel.artwork"));
    assert!(paths("cover").contains(&"panel.artwork"));
}

#[test]
fn needs_say_what_is_missing() {
    use irori_core::HostPlatform::{Linux, Mac, Windows};
    use irori_runtime::graphics::{GpuAdapter, HostGraphics, LsfgVk};
    let amd = GpuAdapter {
        slot: "0000:03:00.0".into(),
        vendor: 0x1002,
        device: 0x744c,
        driver: "amdgpu".into(),
        boot_vga: true,
        model: None,
    };
    let one = HostGraphics {
        adapters: vec![amd.clone()],
        ..Default::default()
    };
    let cx = |host, graphics: Option<&'static HostGraphics>| NeedContext {
        host,
        graphics,
        chosen_gpu: false,
        native_game: false,
        gamemode_available: None,
        use_game_mode: false,
    };
    let one: &'static HostGraphics = Box::leak(Box::new(one));
    assert_eq!(Need::Linux.blocker(&cx(Linux, Some(one))), None);
    assert_eq!(
        Need::Linux.blocker(&cx(Mac, None)),
        Some("settings.needs.linux")
    );
    assert_eq!(
        Need::Linux.blocker(&cx(Windows, None)),
        Some("settings.needs.linux")
    );
    assert_eq!(Need::LinuxGpu.blocker(&cx(Linux, Some(one))), None);
    assert_eq!(
        Need::LinuxGpu.blocker(&cx(Mac, None)),
        Some("settings.needs.linux_mac")
    );
    assert_eq!(
        Need::LinuxGpu.blocker(&cx(Windows, None)),
        Some("settings.needs.linux_windows")
    );
    assert_eq!(
        Need::SeveralGpus.blocker(&cx(Linux, None)),
        Some("settings.needs.probing")
    );
    assert_eq!(
        Need::SeveralGpus.blocker(&cx(Linux, Some(one))),
        Some("settings.needs.several_gpus")
    );
    assert_eq!(
        Need::SmoothMotion.blocker(&cx(Linux, Some(one))),
        Some("settings.needs.nvidia")
    );
    assert_eq!(
        Need::NvidiaDriver.blocker(&cx(Linux, Some(one))),
        Some("settings.needs.nvidia")
    );
    assert_eq!(
        Need::Lsfg.blocker(&cx(Linux, Some(one))),
        Some("settings.needs.lsfg")
    );

    let mut two = one.clone();
    two.adapters.push(GpuAdapter {
        slot: "0000:01:00.0".into(),
        vendor: 0x10de,
        device: 0x2b85,
        driver: "nvidia".into(),
        boot_vga: false,
        model: None,
    });
    two.lsfg = Some(LsfgVk {
        manifest: "/m.json".into(),
        current: false,
        version: None,
        managed: false,
        dll: None,
    });
    let two: &'static HostGraphics = Box::leak(Box::new(two));
    assert_eq!(Need::SeveralGpus.blocker(&cx(Linux, Some(two))), None);
    assert_eq!(Need::NvidiaDriver.blocker(&cx(Linux, Some(two))), None);
    assert_eq!(
        Need::SmoothMotion.blocker(&cx(Linux, Some(two))),
        Some("settings.needs.nvidia_575")
    );
    assert_eq!(
        Need::Lsfg.blocker(&cx(Linux, Some(two))),
        Some("settings.needs.lsfg_update")
    );
    // MAKO alone is enough: it needs no Lossless Scaling.
    let mako: &'static HostGraphics = Box::leak(Box::new(HostGraphics {
        mako: Some("/home/u/.local/bin/mako-launch".into()),
        ..one.clone()
    }));
    assert_eq!(Need::Lsfg.blocker(&cx(Linux, Some(mako))), None);

    let chosen = NeedContext {
        chosen_gpu: true,
        native_game: true,
        ..cx(Linux, Some(two))
    };
    assert_eq!(
        Need::NoChosenGpu.blocker(&chosen),
        Some("settings.needs.no_chosen_gpu")
    );
    assert_eq!(
        Need::WindowsGame.blocker(&chosen),
        Some("settings.needs.windows_game")
    );
    assert_eq!(Need::NoChosenGpu.blocker(&cx(Linux, None)), None);
    let gone = NeedContext {
        chosen_gpu: true,
        ..cx(Linux, Some(one))
    };
    assert_eq!(Need::SeveralGpus.blocker(&gone), None);

    assert_eq!(Need::GameMode.blocker(&cx(Linux, None)), None);
    let gm_present = NeedContext {
        gamemode_available: Some(true),
        ..cx(Linux, None)
    };
    assert_eq!(Need::GameMode.blocker(&gm_present), None);
    let gm_missing_off = NeedContext {
        gamemode_available: Some(false),
        use_game_mode: false,
        ..cx(Linux, None)
    };
    assert_eq!(
        Need::GameMode.blocker(&gm_missing_off),
        Some("settings.needs.gamemode")
    );
    let gm_missing_on = NeedContext {
        gamemode_available: Some(false),
        use_game_mode: true,
        ..cx(Linux, None)
    };
    assert_eq!(Need::GameMode.blocker(&gm_missing_on), None);
}

#[test]
fn native_build_choices_are_per_game() {
    let natives: Vec<_> = FIELDS.iter().filter(|f| f.native_only).collect();
    let paths: Vec<_> = natives.iter().map(|f| f.path).collect();
    assert_eq!(paths, ["steamRuntime", "iroriRosetta"]);
    for field in &natives {
        assert!(field.applies_to_game(true));
        assert_ne!(field.section, FieldSection::Wine);
    }
    // The game defaults offer the Steam runtime, so every native build
    // can start in it without setting each game; Rosetta is per game.
    assert!(natives[0].applies_to_game(false));
    assert!(!natives[1].applies_to_game(false));
    // Rosetta is a Mac's, the Steam runtime Linux's.
    let rosetta = FIELDS.iter().find(|f| f.path == "iroriRosetta").unwrap();
    assert_eq!(
        rosetta.supported_on_host(),
        irori_core::HostPlatform::current() == irori_core::HostPlatform::Mac
    );
}

#[test]
fn controller_and_epic_rows_are_findable() {
    crate::i18n::register();
    let paths = |q: &str| search(q).map(|f| f.path).collect::<Vec<_>>();
    let pads = paths("controller");
    for p in ["panel.controllers", "panel.button-map"] {
        assert!(pads.contains(&p), "{p}");
        assert_eq!(find(p).unwrap().section, FieldSection::Controller);
    }
    assert_eq!(
        find("panel.overlay").unwrap().section,
        FieldSection::General
    );
    assert!(paths("hold").contains(&"iroriUi.bigPictureHoldButton"));
    assert!(paths("rebind").contains(&"panel.button-map"));
    assert!(paths("discord").contains(&"discordClientId"));
    assert!(paths("sync saves").contains(&"panel.sync-saves"));
    assert_eq!(find("panel.sync-saves").unwrap().scope, Scope::GameOnly);
}

#[test]
fn language_choice_lists_every_interface_language_by_native_name() {
    let FieldKind::Choice(options) = find("uiLanguage").unwrap().kind else {
        panic!("uiLanguage is not a choice");
    };
    assert_eq!(options.len(), UI_LANGUAGES.len());
    for (o, lang) in options.iter().zip(UI_LANGUAGES) {
        assert_eq!(o.value, ChoiceValue::Str(lang.code));
        assert_eq!(o.label, Label::Verbatim(lang.native_name));
    }
    assert_eq!(find("uiLanguage").unwrap().section, FieldSection::General);
}

#[test]
fn search_matches_english_text() {
    crate::i18n::register();
    let paths = |q: &str| search(q).map(|f| f.path).collect::<Vec<_>>();
    assert!(paths("default install folder").contains(&"panel.libraryFolders"));
    assert!(paths("language").contains(&"uiLanguage"));
    assert!(paths("silhouette").contains(&"noTrayIcon"));
}

#[test]
fn general_redesign_relocations_and_inverted_toggles() {
    let f = find("disablePlaytimeSync").expect("disablePlaytimeSync");
    assert!(f.inverted, "disablePlaytimeSync should be inverted");
    assert_eq!(f.section, FieldSection::General);
    for moved in [
        "cometSupport",
        "disableGOGPresence",
        "panel.eos-overlay",
        "panel.egl-sync",
    ] {
        assert!(
            find(moved).is_none(),
            "{moved} now lives inside the Stores Hub instead of Settings"
        );
    }
    for path in [
        "startInConsoleMode",
        "iroriUi.bigPictureInGameMode",
        "iroriUi.bigPictureOnController",
        "iroriUi.bigPictureFullscreen",
    ] {
        assert_eq!(find(path).unwrap().section, FieldSection::General, "{path}");
        assert_eq!(
            crate::layout::subtab_of(find(path).unwrap()),
            Some("big-picture")
        );
    }
    assert_eq!(
        find("iroriUi.programIconArt").unwrap().section,
        FieldSection::Advanced
    );
    assert_eq!(
        crate::layout::subtab_of(find("iroriUi.programIconArt").unwrap()),
        Some("artwork")
    );
    for path in [
        "defaultWinePrefixDir",
        "iroriCrossoverBottlesPath",
        "defaultSteamPath",
        "action.open-windows-files",
        "disableLogs",
        "iroriShowLogOnLaunch",
    ] {
        assert_eq!(
            find(path).unwrap().section,
            FieldSection::Advanced,
            "{path}"
        );
    }
    assert_eq!(
        find("defaultWinePrefixDir").unwrap().supported_on_host(),
        !cfg!(windows)
    );
    for removed in [
        "defaultInstallPath",
        "iroriUi.stores.epic",
        "iroriUi.stores.gog",
        "iroriUi.stores.amazon",
        "zoomPlatform",
        "iroriItchIo",
        "iroriXbox",
        "iroriXboxMarket",
        "libraryTopSection",
        "iroriUi.coverFit",
        "iroriUi.storeBadgesOneStore",
        "downloadProtonToSteam",
        "action.manage-caches",
        "iroriCheckForAppUpdates",
    ] {
        assert!(
            find(removed).is_none(),
            "{removed} should no longer be in the settings form registry"
        );
    }
}

#[test]
fn choice_values_match_stored_json() {
    assert!(ChoiceValue::False.matches(&Value::Bool(false)));
    assert!(ChoiceValue::False.matches(&Value::Null));
    assert!(ChoiceValue::Null.matches(&Value::Null));
    assert!(!ChoiceValue::Null.matches(&Value::from("off")));
    assert_eq!(ChoiceValue::Null.to_json(), Value::Null);
    assert!(ChoiceValue::Str("fsr").matches(&Value::from("fsr")));
    assert!(ChoiceValue::Num(3).matches(&Value::from(3)));
    assert!(!ChoiceValue::Num(3).matches(&Value::from("3")));
}

#[test]
fn steam_games_keep_only_what_irori_does_around_the_launch() {
    let applies = |path: &str| find(path).expect(path).applies_to_steam();
    for path in [
        "launcherArgs",
        "beforeLaunchScriptPath",
        "iroriBeforeLaunchScriptAlongside",
        "panel.launchPrograms",
        "panel.performance-hud",
        "panel.optiscaler",
        "iroriReplay.enabled",
        "panel.save-backups",
        "panel.artwork",
        "iroriInSunshine",
        "iroriDiscordPresence",
    ] {
        assert!(applies(path), "{path}");
    }
    for path in [
        "useGameMode",
        "iroriGpu",
        "gamescope.iroriEnabled",
        "enableWineWayland",
    ] {
        assert_eq!(applies(path), cfg!(target_os = "linux"), "{path}");
    }
    assert_eq!(
        applies("enableDXVKFpsLimit"),
        cfg!(any(target_os = "linux", target_os = "windows")),
        "enableDXVKFpsLimit"
    );
    for path in [
        "wineVersion",
        "enviromentOptions",
        "wrapperOptions",
        "steamRuntime",
        "iroriShaderCacheSize",
        "autoSyncSaves",
        "panel.launchPresets",
        "iroriAureliaSteamMode",
    ] {
        assert!(!applies(path), "{path}");
    }

    // With optional Aurelia launch enabled, Steam games unlock the per-game
    // Aurelia Steam mode plus wrappers and environment variables (GameMode
    // already applies to Linux Steam games via Steam launch options).
    for path in [
        "iroriAureliaSteamMode",
        "wrapperOptions",
        "enviromentOptions",
    ] {
        let field = find(path).expect(path);
        assert!(!field.applies_to_steam_for(false), "{path}");
        assert!(field.applies_to_steam_for(true), "{path}");
    }
    let gamemode = find("useGameMode").expect("useGameMode");
    assert_eq!(
        gamemode.applies_to_steam_for(false),
        cfg!(target_os = "linux")
    );
    assert!(gamemode.applies_to_steam_for(true));
}

#[test]
fn performance_hud_and_legacy_overlay_visibility() {
    let hud = find("panel.performance-hud").expect("panel.performance-hud");
    assert_eq!(hud.section, FieldSection::Performance);
    assert_eq!(hud.scope, Scope::GameOnly);
    assert!(hud.applies_to_steam());
    assert_eq!(
        hud.supported_on_host(),
        cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        ))
    );

    let legacy_mango = find("showMangohud").expect("showMangohud");
    assert!(!legacy_mango.supported_on_host());

    let legacy_mango_hidden = find("iroriMangohudHidden").expect("iroriMangohudHidden");
    assert!(!legacy_mango_hidden.supported_on_host());

    let show_fps = find("showFps").expect("showFps");
    assert!(!show_fps.supported_on_host());

    for legacy_gamescope in ["gamescope.enableLimiter", "gamescope.fpsLimiter"] {
        let field = find(legacy_gamescope).expect(legacy_gamescope);
        assert!(!field.supported_on_host());
    }

    let vsync = find("iroriVsync").expect("iroriVsync");
    assert_eq!(vsync.supported_on_host(), cfg!(target_os = "linux"));

    let optiscaler = find("panel.optiscaler").expect("panel.optiscaler");
    assert_eq!(optiscaler.section, FieldSection::Performance);
    assert_eq!(optiscaler.scope, Scope::GameOnly);
    assert!(optiscaler.applies_to_steam());
    assert!(optiscaler.supported_on_host());
}

#[test]
fn search_matches_tooltip_copy() {
    crate::i18n::register();
    let speed = find("maxDownloadSpeed").expect("maxDownloadSpeed");
    assert!(!speed.tooltip_text().is_empty());
    assert!(search("voice calls").any(|f| f.path == "maxDownloadSpeed"));
    assert!(search("stale metadata").any(|f| f.path == "iroriArtCacheLimit"));
    assert!(search("community covers").any(|f| f.path == "steamGridDbApiKey"));
    assert!(search("laptop fans").any(|f| f.path == "enableDXVKFpsLimit"));
}

#[test]
fn appearance_deduplication_and_relocations() {
    crate::i18n::register();

    // Relocated fields live on their logical sections and sub-tabs.
    let middle = find("iroriUi.middleClickScroll").expect("middleClickScroll");
    assert_eq!(middle.section, FieldSection::General);
    assert_eq!(crate::layout::subtab_of(middle), Some("app"));

    for path in [
        "iroriUi.viewerMode",
        "iroriUi.groupCopies",
        "iroriUi.showAgeRatings",
        "iroriUi.ageRatingBoard",
        "iroriUi.trailerAutoplay",
        "iroriUi.libraryOpenDetailsOnSelect",
        "iroriUi.sidebarRecentGames",
        "maxRecentGames",
        "iroriLaunchersRescan",
    ] {
        let f = find(path).unwrap_or_else(|| panic!("missing {path}"));
        assert_eq!(f.section, FieldSection::General, "{path}");
        assert_eq!(crate::layout::subtab_of(f), Some("library"), "{path}");
    }

    let bp_scale = find("iroriUi.bigPictureScale").expect("bigPictureScale");
    assert_eq!(bp_scale.section, FieldSection::General);
    assert_eq!(crate::layout::subtab_of(bp_scale), Some("big-picture"));

    // Appearance stays flat (no sub-tabs) and points to Library Look.
    let shortcut = find("panel.library-look-shortcut").expect("library-look-shortcut");
    assert_eq!(shortcut.section, FieldSection::Appearance);
    assert_eq!(crate::layout::subtab_of(shortcut), None);
    for query in [
        "cover size",
        "store badges",
        "cover corners",
        "library layout",
        "recently played",
        "box art",
        "one store",
    ] {
        assert!(
            search(query).any(|f| f.path == "panel.library-look-shortcut"),
            "expected search({query:?}) to surface Library Look shortcut"
        );
    }

    // Merged and Look-owned duplicates are not repeated in Settings -> Appearance.
    for removed in [
        "iroriUi.tileSize",
        "iroriUi.libraryLayout",
        "iroriUi.coverShape",
        "iroriUi.coverCorners",
        "iroriUi.coverCaption",
        "iroriUi.showStoreBadges",
        "iroriUi.storeBadgesAlways",
        "iroriUi.coverCompatBadges",
        "iroriUi.coverFavourite",
        "iroriUi.coverCategories",
        "iroriUi.libraryGreeting",
        "iroriUi.libraryFocusCoverSize",
        "iroriUi.systemAccent",
        "disableAnimations",
    ] {
        assert!(
            find(removed).is_none(),
            "{removed} should not be duplicated"
        );
    }

    // Legacy search terms still land on the unified Appearance fields.
    assert!(search("disable animations").any(|f| f.path == "iroriUi.reduceMotion"));
    assert!(search("system accent").any(|f| f.path == "iroriUi.accentColor"));
}

#[test]
fn tray_icon_capsule_unifies_legacy_tray_toggles_and_is_searchable() {
    crate::i18n::register();
    let field = find("noTrayIcon").expect("noTrayIcon");
    assert_eq!(field.section, FieldSection::General);
    assert_eq!(field.scope, Scope::App);
    assert_eq!(field.kind, FieldKind::Custom(CustomKind::TrayIcon));
    assert!(field.supported_on_host());
    assert!(find("darkTrayIcon").is_none());
    assert!(find("iroriGenericTrayIcon").is_none());

    for query in [
        "tray icon",
        "generic tray",
        "dark tray",
        "silhouette",
        "symbolic",
    ] {
        assert!(
            search(query).any(|f| f.path == "noTrayIcon"),
            "expected search({query:?}) to surface unified tray icon capsule"
        );
    }
}

#[test]
fn groups_within_section_and_subtab_are_contiguous() {
    use std::collections::{HashMap, HashSet};

    type Bucket = (FieldSection, Option<&'static str>);
    type Seen = (Option<&'static str>, HashSet<&'static str>);

    // SettingsForm emits a new group header whenever `spec.group` changes while
    // iterating `FIELDS`. Splitting a group across non-contiguous positions in
    // the same (section, subtab) renders duplicate headers.
    let mut state: HashMap<Bucket, Seen> = HashMap::new();
    for spec in FIELDS {
        let bucket = (spec.section, crate::layout::subtab_of(spec));
        let (current, closed) = state
            .entry(bucket)
            .or_insert_with(|| (None, HashSet::new()));
        if *current != Some(spec.group) {
            if let Some(prev) = *current {
                closed.insert(prev);
            }
            assert!(
                !closed.contains(spec.group),
                "group {:?} is split non-contiguously in {:?} (subtab {:?}) at field {}",
                spec.group,
                spec.section,
                bucket.1,
                spec.path
            );
            *current = Some(spec.group);
        }
    }
}

#[test]
fn broken_anticheat_is_linux_only_and_saves_heading_matches_page() {
    let field = find("allowInstallationBrokenAnticheat").expect("allowInstallationBrokenAnticheat");
    assert_eq!(field.supported_on_host(), cfg!(target_os = "linux"));
    assert_eq!(FieldSection::Saves.label_key(), "settings.page.backup");
}

#[test]
fn game_page_appearance_controls_are_registered_cross_platform_and_searchable() {
    crate::i18n::register();

    let about = find("iroriUi.aboutSectionSize").expect("iroriUi.aboutSectionSize");
    assert_eq!(about.section, FieldSection::Appearance);
    assert_eq!(about.scope, Scope::App);
    assert!(about.supported_on_host());
    assert!(crate::layout::is_segmented_choice(about.path));

    let compat =
        find("iroriUi.showGamePageCompatBadges").expect("iroriUi.showGamePageCompatBadges");
    assert_eq!(compat.section, FieldSection::Appearance);
    assert_eq!(compat.scope, Scope::App);
    assert!(compat.supported_on_host());

    let details = find("panel.default-detail-rows").expect("panel.default-detail-rows");
    assert_eq!(details.section, FieldSection::Appearance);
    assert_eq!(details.scope, Scope::App);
    assert!(details.supported_on_host());
    assert_eq!(details.kind, FieldKind::Panel(PanelKind::DefaultDetailRows));

    assert!(search("about height").any(|f| f.path == "iroriUi.aboutSectionSize"));
    assert!(search("protondb").any(|f| f.path == "iroriUi.showGamePageCompatBadges"));
    assert!(search("default details rows").any(|f| f.path == "panel.default-detail-rows"));
}

#[test]
fn disable_umu_is_inverted_and_gamescope_hdr_is_registered() {
    let umu = find("disableUMU").expect("disableUMU");
    assert!(
        umu.inverted,
        "disableUMU should be presented as a positive toggle"
    );
    let hdr = find("gamescope.enableHdr").expect("gamescope.enableHdr");
    assert_eq!(hdr.section, FieldSection::Performance);
    assert_eq!(hdr.supported_on_host(), cfg!(target_os = "linux"));
}

#[test]
fn sandbox_fields_match_linux_and_windows_support() {
    let no_net = find("iroriSandbox.noNetwork").expect("iroriSandbox.noNetwork");
    let no_home = find("iroriSandbox.noHome").expect("iroriSandbox.noHome");
    let win_panel = find("panel.windows-sandbox").expect("panel.windows-sandbox");
    let linux_or_win = cfg!(any(target_os = "linux", windows));
    assert_eq!(no_net.supported_on_host(), linux_or_win);
    assert_eq!(no_home.supported_on_host(), linux_or_win);
    assert_eq!(win_panel.supported_on_host(), cfg!(windows));
    assert_eq!(no_net.group, "settings.group.sandbox");
    assert_eq!(no_home.group, "settings.group.sandbox");
    assert_eq!(win_panel.group, "settings.group.sandbox");
}

/// Keep conditional controls registered even on hosts where they're hidden.
/// A rename requires reviewing deep links, defaults and per-game overrides.
#[test]
fn compatibility_and_launch_keep_their_registered_controls() {
    for path in [
        "wineVersion",
        "winePrefix",
        "iroriPrefixProfile",
        "wineCrossoverBottle",
        "enableEsync",
        "enableFsync",
        "iroriNtsync",
        "enableMsync",
        "iroriRetinaMode",
        "iroriMetalFxDlss",
        "autoInstallDxvk",
        "autoInstallVkd3d",
        "autoInstallDxvkNvapi",
        "iroriDxvkVersion",
        "iroriVkd3dVersion",
        "iroriDescriptorHeap",
        "preferSystemLibs",
        "iroriUseDxmt",
        "iroriDxmtVersion",
        "eacRuntime",
        "battlEyeRuntime",
        "disableUMU",
        "iroriUmuId",
        "panel.umu",
        "iroriDllOverrides",
        "iroriAutoProxyDlls",
        "iroriProtonPreferSdl",
        "enableWoW64",
        "iroriNoWine",
        "panel.launchPresets",
        "launcherArgs",
        "panel.howItStarts",
        "panel.steamLaunchOptions",
        "iroriAureliaSteamMode",
        "iroriGogLaunchMode",
        "targetExe",
        "iroriBypassLauncher",
        "iroriWorkingDir",
        "iroriSessionTrackMode",
        "iroriSessionTrackProcess",
        "iroriSessionTrackFolder",
        "language",
        "iroriControllerProfile",
        "iroriScControllerProfile",
        "iroriVirtualXboxPad",
        "iroriSteamAppId",
        "iroriInSunshine",
        "iroriDiscordPresence",
        "iroriSteamOverlay",
        "steamRuntime",
        "iroriRosetta",
        "wrapperOptions",
        "enviromentOptions",
        "beforeLaunchScriptPath",
        "iroriBeforeLaunchScriptAlongside",
        "afterLaunchScriptPath",
        "panel.actions",
        "panel.launchPrograms",
        "offlineMode",
        "ignoreGameUpdates",
        "panel.windows-sandbox",
        "iroriSandbox.noNetwork",
        "iroriSandbox.noHome",
        "panel.store-sandbox",
        "verboseLogs",
        "iroriWindowsGpu",
        "iroriHideGpu",
    ] {
        assert!(
            super::find(path).is_some(),
            "missing compatibility or launch control: {path}"
        );
    }
}

#[test]
fn cnc_ddraw_field_is_linux_wine_toggle_and_searchable() {
    crate::i18n::register();
    let field = find("iroriCncDdraw").expect("iroriCncDdraw");
    assert_eq!(field.section, FieldSection::Wine);
    assert_eq!(field.scope, Scope::Shared);
    assert_eq!(field.kind, FieldKind::Toggle);
    assert_eq!(field.group, "settings.group.graphics_translation");
    assert_eq!(field.supported_on_host(), cfg!(target_os = "linux"));
    assert!(field.applies_to_game(true));
    assert!(field.applies_to_game(false));
    assert_eq!(
        search("cnc-ddraw").any(|f| f.path == "iroriCncDdraw"),
        cfg!(target_os = "linux")
    );
    assert_eq!(
        search("directdraw").any(|f| f.path == "iroriCncDdraw"),
        cfg!(target_os = "linux")
    );
}

#[test]
fn wine_dpi_available_in_nonsteam_linux_settings() {
    let dpi = find("iroriWineDpi").expect("Wine DPI preference");
    assert_eq!(dpi.supported_on_host(), cfg!(target_os = "linux"));
    assert!(!dpi.applies_to_steam());
    for term in ["dpi", "small", "scaling"] {
        assert!(dpi.matches(term));
    }
}

#[test]
fn bypass_launcher_and_target_exe_registry_metadata() {
    crate::i18n::register();
    let bypass = find("iroriBypassLauncher").expect("iroriBypassLauncher");
    assert_eq!(bypass.section, FieldSection::Launch);
    assert_eq!(bypass.scope, Scope::GameOnly);
    assert_eq!(bypass.kind, FieldKind::Toggle);
    assert!(!bypass.applies_to_steam());
    for term in ["bypass", "morrowind", "skyrim", "secondary"] {
        assert!(bypass.matches(term), "expected bypass to match {term}");
    }
    let target = find("targetExe").expect("targetExe");
    for term in ["mod", "map editor", "creation kit"] {
        assert!(target.matches(term), "expected targetExe to match {term}");
    }
}
