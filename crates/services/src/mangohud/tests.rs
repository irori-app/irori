use std::time::{Duration, Instant};

use irori_core::{Paths, Runner};

use super::*;
use crate::games::RunningGame;

async fn test_paths_guard() -> tokio::sync::MutexGuard<'static, ()> {
    static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    static GUARD: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    let guard = GUARD
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    guard
}

#[tokio::test]
async fn sync_live_mangohud_updates_matching_running_sessions_in_place() {
    let _guard = test_paths_guard().await;
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");

    let g_global = GameId::new(Runner::Gog, "sync_live_global_game");
    let g_limited = GameId::new(Runner::Gog, "sync_live_other_limiter");
    let g_custom = GameId::new(Runner::Gog, "sync_live_custom_game");

    let seed = |id: &GameId, base: &str, state: MangoState, source: &str| {
        let path = irori_runtime::mangohud::session_path(id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            irori_runtime::mangohud::session_config_with_source(base, state, Some(source)),
        )
        .unwrap();
        path
    };

    let global_path = seed(
        &g_global,
        "legacy_layout=false\npreset=3,4,1,2\n",
        MangoState {
            visible: true,
            fps_limit: Some(60),
            limits: true,
        },
        "global",
    );
    let other_limiter_path = seed(
        &g_limited,
        "legacy_layout=false\npreset=3,4,1,2\n",
        MangoState {
            visible: false,
            fps_limit: None,
            limits: false,
        },
        "global",
    );
    let custom_path = seed(
        &g_custom,
        "legacy_layout=false\npreset=2,3,4,1\n",
        MangoState {
            visible: true,
            fps_limit: Some(90),
            limits: true,
        },
        "gog_sync_live_custom_game",
    );

    #[cfg(unix)]
    let inode_before = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&global_path).unwrap().ino()
    };

    {
        let mut running = backend.running.lock();
        for id in [&g_global, &g_limited, &g_custom] {
            running.insert(
                id.clone(),
                RunningGame {
                    pid: 1,
                    started: Instant::now(),
                    stopping: false,
                    watch: None,
                    sandbox: None,
                    sandbox_job: None,
                    process_job: None,
                    stop_tokens: Vec::new(),
                    watch_folder: None,
                    elevated: false,
                    handoff: None,
                    wine_prefix: None,
                    background: Default::default(),
                    auto_play_revert: None,
                },
            );
        }
    }

    backend
        .sync_live_mangohud(LiveMangoHudSync {
            conf_name: "global".into(),
            config_body: "legacy_layout=false\npreset=5,1,2,3,4\ntoggle_preset=Shift_L+F9\n".into(),
            presets_body: "[preset 1]\nfps_only=1\n".into(),
            fps_limit_update: Some(Some(120)),
            no_display_update: None,
        })
        .await
        .unwrap();

    let paths = Paths::get();
    assert_eq!(
        std::fs::read_to_string(paths.mangohud_presets_file("global")).unwrap(),
        "[preset 1]\nfps_only=1\n"
    );
    assert!(
        std::fs::read_to_string(paths.mangohud_config_file("global"))
            .unwrap()
            .contains("toggle_preset=Shift_L+F9")
    );

    // Matching session with MangoHud as limiter gets base config + new fps_limit, same inode.
    let global_after = std::fs::read_to_string(&global_path).unwrap();
    assert!(global_after.contains("preset=5,1,2,3,4"));
    assert!(global_after.contains("toggle_preset=Shift_L+F9"));
    assert_eq!(
        irori_runtime::mangohud::parse_state(&global_after),
        Some(MangoState {
            visible: true,
            fps_limit: Some(120),
            limits: true,
        })
    );
    assert_eq!(
        irori_runtime::mangohud::parse_source(&global_after),
        Some("global")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&global_path).unwrap().ino(),
            inode_before,
            "in-place rewrite must preserve session inode for MangoHud inotify"
        );
    }

    // Matching session with another limiter gets base config but keeps limits=false and visible=false.
    let limited_after = std::fs::read_to_string(&other_limiter_path).unwrap();
    assert!(limited_after.contains("preset=5,1,2,3,4"));
    assert_eq!(
        irori_runtime::mangohud::parse_state(&limited_after),
        Some(MangoState {
            visible: false,
            fps_limit: None,
            limits: false,
        })
    );

    // Unrelated per-game custom session is untouched.
    let custom_after = std::fs::read_to_string(&custom_path).unwrap();
    assert!(custom_after.contains("preset=2,3,4,1"));
    assert!(!custom_after.contains("toggle_preset=Shift_L+F9"));
    assert_eq!(
        irori_runtime::mangohud::parse_state(&custom_after),
        Some(MangoState {
            visible: true,
            fps_limit: Some(90),
            limits: true,
        })
    );

    // Per-game live sync promotes a running global-sourced session in place.
    let custom_profile = irori_settings_schema::MangoHudProfile {
        fps_limit: Some(45),
        ..Default::default()
    };
    backend
        .sync_game_mangohud_live(&g_global, &custom_profile, Some(Some(45)), Some(false))
        .await
        .unwrap();
    let promoted = std::fs::read_to_string(&global_path).unwrap();
    assert_eq!(
        irori_runtime::mangohud::parse_source(&promoted),
        Some("gog_sync_live_global_game")
    );
    assert_eq!(
        irori_runtime::mangohud::parse_state(&promoted),
        Some(MangoState {
            visible: true,
            fps_limit: Some(45),
            limits: true,
        })
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(std::fs::metadata(&global_path).unwrap().ino(), inode_before);
    }

    // Steam game without a runtime session file falls back to managed global.conf.
    let steam_game = GameId::new(Runner::Steam, "1091500");
    let steam_state = backend
        .mangohud(&steam_game)
        .await
        .expect("Steam game falls back to global.conf");
    assert!(steam_state.limits);
    let updated_steam = backend
        .set_mangohud(
            &steam_game,
            MangoState {
                visible: false,
                fps_limit: Some(72),
                limits: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated_steam.fps_limit, Some(72));
    assert!(!updated_steam.visible);

    for id in [&g_global, &g_limited, &g_custom] {
        irori_runtime::mangohud::remove_session(id);
    }
}

#[tokio::test]
async fn scheduled_live_mangohud_sync_coalesces_burst_and_preserves_updates() {
    let _guard = test_paths_guard().await;
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    let game = GameId::new(Runner::Gog, "coalesce_live_game");
    let session_path = irori_runtime::mangohud::session_path(&game);
    std::fs::create_dir_all(session_path.parent().unwrap()).unwrap();
    std::fs::write(
        &session_path,
        irori_runtime::mangohud::session_config_with_source(
            "legacy_layout=false\n",
            MangoState {
                visible: true,
                fps_limit: Some(60),
                limits: true,
            },
            Some("burst_scope"),
        ),
    )
    .unwrap();
    backend.running.lock().insert(
        game.clone(),
        RunningGame {
            pid: 2,
            started: Instant::now(),
            stopping: false,
            watch: None,
            sandbox: None,
            sandbox_job: None,
            process_job: None,
            stop_tokens: Vec::new(),
            watch_folder: None,
            elevated: false,
            handoff: None,
            wine_prefix: None,
            background: Default::default(),
            auto_play_revert: None,
        },
    );

    let debounce = Duration::from_millis(30);
    // First edit sets fps_limit + no_display; subsequent rapid edits change
    // only layout without touching fps_limit/no_display.
    backend.schedule_live_sync_job(
        "burst_scope".into(),
        PendingSyncJob::Raw(LiveMangoHudSync {
            conf_name: "burst_scope".into(),
            config_body: "legacy_layout=false\nfont_scale=1.00\n".into(),
            presets_body: "[preset 1]\nfps_only=1\n".into(),
            fps_limit_update: Some(Some(45)),
            no_display_update: Some(true),
        }),
        debounce,
    );
    for step in 1..=8 {
        backend.schedule_live_sync_job(
            "burst_scope".into(),
            PendingSyncJob::Raw(LiveMangoHudSync {
                conf_name: "burst_scope".into(),
                config_body: format!("legacy_layout=false\nfont_scale=1.{step}0\n"),
                presets_body: "[preset 1]\nfps_only=1\n".into(),
                fps_limit_update: None,
                no_display_update: None,
            }),
            debounce,
        );
    }

    tokio::time::sleep(Duration::from_millis(120)).await;
    let conf_text =
        std::fs::read_to_string(Paths::get().mangohud_config_file("burst_scope")).unwrap();
    assert!(conf_text.contains("font_scale=1.80"), "{conf_text}");

    let session_after = std::fs::read_to_string(&session_path).unwrap();
    assert!(session_after.contains("font_scale=1.80"), "{session_after}");
    assert_eq!(
        irori_runtime::mangohud::parse_state(&session_after),
        Some(MangoState {
            visible: false,
            fps_limit: Some(45),
            limits: true,
        })
    );
    irori_runtime::mangohud::remove_session(&game);
}

#[tokio::test]
async fn global_presets_sync_propagates_to_per_game_sidecars_not_preview() {
    let _guard = test_paths_guard().await;
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    let paths = Paths::get();
    let game_conf = paths.mangohud_config_file("steam_1282100");
    let game_presets = paths.mangohud_presets_file("steam_1282100");
    let preview_presets = paths.mangohud_presets_file("preview");
    std::fs::create_dir_all(paths.mangohud_dir()).unwrap();
    std::fs::write(&game_conf, "legacy_layout=false\npreset=5,1,2,3,4\n").unwrap();
    std::fs::write(&game_presets, "[preset 5]\ngpu_stats\n").unwrap();
    std::fs::write(&preview_presets, "[preset 5]\npreview_only\n").unwrap();

    let fresh_presets = "[preset 5]\ngpu_stats\ngpu_fan\nwine\n";
    backend
        .sync_live_mangohud(LiveMangoHudSync {
            conf_name: "global".into(),
            config_body: "legacy_layout=false\npreset=5,1,2,3,4\n".into(),
            presets_body: fresh_presets.into(),
            fps_limit_update: None,
            no_display_update: None,
        })
        .await
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(&game_presets).unwrap(),
        fresh_presets,
        "per-game sidecar presets must receive updated global custom slots"
    );
    assert_eq!(
        std::fs::read_to_string(&preview_presets).unwrap(),
        "[preset 5]\npreview_only\n",
        "preview sidecar must stay isolated"
    );
}

#[tokio::test]
async fn sync_global_mangohud_live_toggles_no_display_in_conf_file() {
    let _guard = test_paths_guard().await;
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    let conf_path = Paths::get().mangohud_config_file("global");
    let has_no_display = |text: &str| text.lines().any(|line| line.trim() == "no_display");

    // Start with global HUD enabled.
    backend.settings.update_app(|app| {
        app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
        app.hud.mangohud.no_display = false;
        app.hud.mangohud.fps_limit = None;
    });
    backend
        .sync_global_mangohud_live(None, Some(false))
        .await
        .unwrap();
    let initial = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !has_no_display(&initial),
        "enabled global HUD must not write no_display:\n{initial}"
    );

    // Toggle global HUD OFF -> global.conf must receive `no_display`.
    backend.settings.update_app(|app| {
        app.hud.mode = irori_settings_schema::GlobalHudMode::Off;
    });
    backend
        .sync_global_mangohud_live(None, Some(true))
        .await
        .unwrap();
    let disabled = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        has_no_display(&disabled),
        "disabled global HUD must write no_display:\n{disabled}"
    );

    // Subsequent FPS/layout edit while still Off (no_display_update = None) must keep `no_display`.
    backend.settings.update_app(|app| {
        app.hud.mangohud.fps_limit = Some(60);
    });
    backend
        .sync_global_mangohud_live(Some(Some(60)), None)
        .await
        .unwrap();
    let edited_while_off = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        has_no_display(&edited_while_off),
        "editing FPS while global HUD is Off must keep no_display:\n{edited_while_off}"
    );
    assert!(
        edited_while_off.contains("fps_limit=60\n"),
        "FPS limit should still update in global.conf:\n{edited_while_off}"
    );

    // Toggle global HUD back ON -> global.conf must drop `no_display`.
    backend.settings.update_app(|app| {
        app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    });
    backend
        .sync_global_mangohud_live(None, Some(false))
        .await
        .unwrap();
    let reenabled = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !has_no_display(&reenabled),
        "re-enabled global HUD must drop no_display:\n{reenabled}"
    );
}

#[tokio::test]
async fn sync_game_mangohud_live_toggles_no_display_in_conf_file() {
    let _guard = test_paths_guard().await;
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    let id = GameId::new(Runner::Steam, "1091500_live_toggle");
    let conf_name = format!("{}_{}", id.runner.id(), id.app_name);
    let conf_path = Paths::get().mangohud_config_file(&conf_name);
    let has_no_display = |text: &str| text.lines().any(|line| line.trim() == "no_display");

    // Per-game HUD enabled.
    let mut gs = backend.settings.game(&id);
    gs.game_hud.mode = irori_settings_schema::GameHudMode::Custom;
    backend.settings.set_game(&id, &gs);
    let mut profile = irori_settings_schema::MangoHudProfile {
        no_display: false,
        ..Default::default()
    };
    backend
        .sync_game_mangohud_live(&id, &profile, None, Some(false))
        .await
        .unwrap();
    let initial = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !has_no_display(&initial),
        "enabled per-game HUD must not write no_display:\n{initial}"
    );

    // Toggle per-game HUD OFF -> conf_path must receive `no_display`.
    gs.game_hud.mode = irori_settings_schema::GameHudMode::Disabled;
    backend.settings.set_game(&id, &gs);
    backend
        .sync_game_mangohud_live(&id, &profile, None, Some(true))
        .await
        .unwrap();
    let disabled = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        has_no_display(&disabled),
        "disabled per-game HUD must write no_display:\n{disabled}"
    );

    // Subsequent FPS edit with `no_display_update = None` while Disabled must keep `no_display`.
    profile.fps_limit = Some(90);
    profile.no_display = false;
    backend
        .sync_game_mangohud_live(&id, &profile, Some(Some(90)), None)
        .await
        .unwrap();
    let edited_while_disabled = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        has_no_display(&edited_while_disabled),
        "editing FPS while per-game HUD is Disabled must keep no_display:\n{edited_while_disabled}"
    );
    assert!(
        edited_while_disabled.contains("fps_limit=90\n"),
        "FPS limit should update in per-game conf:\n{edited_while_disabled}"
    );

    // Toggle per-game HUD back ON -> conf_path must drop `no_display` even if profile had it set.
    gs.game_hud.mode = irori_settings_schema::GameHudMode::Custom;
    backend.settings.set_game(&id, &gs);
    profile.no_display = true;
    backend
        .sync_game_mangohud_live(&id, &profile, None, Some(false))
        .await
        .unwrap();
    let reenabled = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !has_no_display(&reenabled),
        "re-enabled per-game HUD must drop no_display:\n{reenabled}"
    );

    // Follow-up FPS edit with `no_display_update = None` while the conf is already
    // visible must NOT re-inject `no_display` even if profile.no_display ("Start hidden") is true.
    profile.fps_limit = Some(120);
    profile.no_display = true;
    backend
        .sync_game_mangohud_live(&id, &profile, Some(Some(120)), None)
        .await
        .unwrap();
    let edited_while_visible = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !has_no_display(&edited_while_visible),
        "editing FPS while HUD is visible must not re-inject no_display:\n{edited_while_visible}"
    );
    assert!(
        edited_while_visible.contains("fps_limit=120\n"),
        "FPS limit should update in visible per-game conf:\n{edited_while_visible}"
    );
}
