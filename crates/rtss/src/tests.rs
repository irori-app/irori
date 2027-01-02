use super::*;
use irori_core::{Paths, Runner};
use irori_settings_schema::GlobalHudMode;

#[test]
fn classify_rtss_state_covers_full_status_matrix() {
    // 1. Not installed, not running
    assert_eq!(
        classify_rtss_state(RtssProbeInputs {
            external_installed: false,
            shared_memory: RtssAccessState::NotRunning,
            rtss_process_elevated: None,
            tracked_game_elevated: false,
        }),
        RtssState::NotInstalled
    );

    // 2. Installed, not running
    assert_eq!(
        classify_rtss_state(RtssProbeInputs {
            external_installed: true,
            shared_memory: RtssAccessState::NotRunning,
            rtss_process_elevated: None,
            tracked_game_elevated: false,
        }),
        RtssState::InstalledNotRunning
    );

    // 3. Running standard (non-elevated) with non-elevated game
    assert_eq!(
        classify_rtss_state(RtssProbeInputs {
            external_installed: true,
            shared_memory: RtssAccessState::Connected,
            rtss_process_elevated: Some(false),
            tracked_game_elevated: false,
        }),
        RtssState::RunningStandard
    );

    // 4. Running elevated (blocked for non-admin Irori)
    let snap_blocked = RtssStatusSnapshot::from_probes(
        Some(PathBuf::from(
            r"C:\Program Files (x86)\RivaTuner Statistics Server",
        )),
        String::new(),
        RtssAccessState::ElevationBlocked,
        Some(true),
        false,
        false,
        false,
    );
    assert_eq!(snap_blocked.state, RtssState::RunningElevated);
    assert!(snap_blocked.running);
    assert!(snap_blocked.rtss_elevated);
    assert!(snap_blocked.elevation_blocked);
    assert!(!snap_blocked.osd_writable);

    // 5. Running elevated and writable (e.g. matching elevation)
    let snap_elev_ok = RtssStatusSnapshot::from_probes(
        Some(PathBuf::from(
            r"C:\Program Files (x86)\RivaTuner Statistics Server",
        )),
        String::new(),
        RtssAccessState::Connected,
        Some(true),
        true,
        false,
        false,
    );
    assert_eq!(snap_elev_ok.state, RtssState::RunningElevated);
    assert!(snap_elev_ok.osd_writable);
    assert!(!snap_elev_ok.game_elevation_mismatch);

    // 6. Elevated game with standard RTSS -> ElevationMismatchForGame
    let snap_mismatch = RtssStatusSnapshot::from_probes(
        Some(PathBuf::from(
            r"C:\Program Files (x86)\RivaTuner Statistics Server",
        )),
        String::new(),
        RtssAccessState::Connected,
        Some(false),
        true,
        false,
        false,
    );
    assert_eq!(snap_mismatch.state, RtssState::ElevationMismatchForGame);
    assert!(snap_mismatch.game_elevation_mismatch);
    assert!(snap_mismatch.running);
}

#[test]
fn session_lifecycle_never_mutates_rtss_directory_or_creates_managed_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let data_root = tmp.path().join("irori-root");
    let rtss_dir = tmp.path().join("external-rtss");
    let profiles_dir = rtss_dir.join("Profiles");
    std::fs::create_dir_all(&profiles_dir).expect("profiles dir");
    std::fs::write(rtss_dir.join("RTSS.exe"), b"MZ-fake").expect("exe");
    let orig_cfg = b"[Settings]\r\nStartMinimized=0\r\nUserKey=keep\r\n";
    let orig_global = b"[OSD]\r\nEnableOSD=1\r\nPositionX=42\r\n[Framerate]\r\nLimit=120\r\n";
    let orig_game_prof = b"[Framerate]\r\nLimit=90\r\n";
    std::fs::write(rtss_dir.join("RTSS.cfg"), orig_cfg).expect("rtss.cfg");
    std::fs::write(profiles_dir.join("Global"), orig_global).expect("Global");
    std::fs::write(profiles_dir.join("game.exe.cfg"), orig_game_prof).expect("game.exe.cfg");

    let svc = RtssService::default();
    let id = GameId::new(Runner::Sideload, "zero-mutation-test");
    let mut app = AppSettings::default();
    app.hud.mode = GlobalHudMode::IroriProfile;
    let settings = GameSettings::default();

    let notice = svc.begin_session_with_access(
        (&id, "Zero Mutation Game", 0),
        &app,
        &settings,
        false,
        RtssAccessState::NotRunning,
    );
    assert_eq!(notice, None);

    svc.inner.lock().last_access = RtssAccessState::Connected;
    let pid_notice = svc.set_session_pid_with_elevation(&id, 4242, true);
    assert_eq!(pid_notice, Some(RtssSessionNotice::GameElevationMismatch));

    svc.sync_global_live(&app, Some(Some(60)), Some(false));
    let mut custom_settings = settings.clone();
    custom_settings.game_hud.mode = irori_settings_schema::GameHudMode::Custom;
    svc.sync_game_live(
        &id,
        &app,
        &custom_settings,
        &app.hud.mangohud,
        Some(Some(75)),
        Some(true),
    );
    svc.end_session(&id);
    svc.shutdown();

    assert_eq!(
        std::fs::read(rtss_dir.join("RTSS.cfg")).expect("read RTSS.cfg"),
        orig_cfg
    );
    assert_eq!(
        std::fs::read(profiles_dir.join("Global")).expect("read Global"),
        orig_global
    );
    assert_eq!(
        std::fs::read(profiles_dir.join("game.exe.cfg")).expect("read game.exe.cfg"),
        orig_game_prof
    );
    assert!(!profiles_dir.join("irori.exe.cfg").exists());
    assert!(!profiles_dir.join("irori-sign-in.exe.cfg").exists());
    assert!(!data_root.join("tools").join("rtss").exists());
    assert!(
        !Paths::under(&data_root)
            .state_dir()
            .join("rtss-session.json")
            .exists()
    );
}

#[test]
fn sync_game_live_preserves_active_fps_cap_when_toggling_metrics() {
    let svc = RtssService::default();
    let id = GameId::new(Runner::Steam, "test-app");
    let initial_profile = MangoHudProfile {
        gpu_fan: true,
        fps_limit: None,
        ..Default::default()
    };
    svc.inner.lock().sessions.insert(
        id.clone(),
        ActiveGameSession {
            game_name: "Test".into(),
            pid: 1234,
            elevated: false,
            launch_refs: 1,
            profile: initial_profile,
            fps_limit: Some(40),
            limiter: RtssLimiterOptions::default(),
            hidden: false,
            uses_global: false,
        },
    );

    let edited = MangoHudProfile {
        gpu_fan: false,
        fps_limit: None,
        ..Default::default()
    };
    let app = AppSettings::default();
    let mut gs = GameSettings::default();
    gs.game_hud.mode = irori_settings_schema::GameHudMode::Custom;
    svc.sync_game_live(&id, &app, &gs, &edited, None, None);

    let st = svc.inner.lock();
    let sess = st.sessions.get(&id).expect("session");
    assert_eq!(sess.fps_limit, Some(40));
    assert_eq!(sess.profile.fps_limit, Some(40));
    assert!(!sess.profile.gpu_fan);
    drop(st);

    svc.sync_game_live(&id, &app, &gs, &edited, Some(Some(60)), None);
    assert_eq!(
        svc.inner.lock().sessions.get(&id).unwrap().fps_limit,
        Some(60)
    );
}

#[test]
fn switching_to_your_system_mode_hides_irori_osd_slot_live() {
    let svc = RtssService::default();
    let id = GameId::new(Runner::Steam, "system-rtss-app");
    let mut app = AppSettings::default();
    app.hud.mode = GlobalHudMode::IroriProfile;
    let mut gs = GameSettings::default();
    svc.begin_session_with_access(
        (&id, "System RTSS Game", 0),
        &app,
        &gs,
        false,
        RtssAccessState::NotRunning,
    );
    assert!(!svc.inner.lock().sessions.get(&id).unwrap().hidden);

    app.hud.mode = GlobalHudMode::MangoHudUserConfig;
    svc.sync_global_live(&app, None, None);
    assert!(svc.inner.lock().sessions.get(&id).unwrap().hidden);

    app.hud.mode = GlobalHudMode::IroriProfile;
    svc.sync_global_live(&app, None, None);
    assert!(!svc.inner.lock().sessions.get(&id).unwrap().hidden);

    gs.game_hud.mode = irori_settings_schema::GameHudMode::MangoHudUserConfig;
    svc.sync_game_live(&id, &app, &gs, &app.hud.mangohud, None, None);
    assert!(svc.inner.lock().sessions.get(&id).unwrap().hidden);
}

#[test]
fn end_session_keeps_active_session_until_last_overlapping_launch_exits() {
    let svc = RtssService::default();
    let id = GameId::new(Runner::Steam, "relaunch-game");
    svc.inner.lock().sessions.insert(
        id.clone(),
        ActiveGameSession {
            game_name: "Relaunch".into(),
            pid: 2000,
            elevated: false,
            launch_refs: 2,
            profile: MangoHudProfile::default(),
            fps_limit: Some(60),
            limiter: RtssLimiterOptions::default(),
            hidden: false,
            uses_global: false,
        },
    );

    svc.end_session(&id);
    assert_eq!(svc.inner.lock().sessions.get(&id).unwrap().launch_refs, 1);

    svc.end_session(&id);
    assert!(svc.inner.lock().sessions.is_empty());
}
