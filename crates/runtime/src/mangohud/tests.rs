use super::*;

const USER: &str = "# my HUD\nposition=top-right\nfps_limit=144,60\ngpu_stats\n";

#[test]
fn the_session_file_keeps_the_users_lines_and_adds_irori_s() {
    assert_eq!(initial_state(USER, false, Some(0), true).fps_limit, None);
    let state = initial_state(USER, false, None, true);
    assert_eq!(
        state,
        MangoState {
            visible: true,
            fps_limit: Some(144),
            limits: true,
        },
        "the user's first limit"
    );
    let file = session_config(USER, state);
    assert_eq!(
        file,
        "# Written by Irori for this session; it goes when the game exits.\n\
         # my HUD\nposition=top-right\ngpu_stats\n# irori\nfps_limit=144\n"
    );
    assert_eq!(parse_state(&file), Some(state));

    // Hidden, with Irori's own limit, then changed during play.
    let start = initial_state(USER, true, Some(60), true);
    let file = session_config(USER, start);
    assert_eq!(parse_state(&file), Some(start));
    let shown = MangoState {
        visible: true,
        fps_limit: None,
        limits: true,
    };
    let changed = session_config(&file, shown);
    assert_eq!(parse_state(&changed), Some(shown));
    assert!(changed.contains("position=top-right"));
    assert_eq!(changed.matches("# irori").count(), 1, "one marker");
    assert_eq!(changed.matches("Written by Irori").count(), 1, "one header");
    // A file that isn't Irori's says nothing.
    assert_eq!(parse_state(USER), None);
    assert!(!initial_state("no_display\n", false, None, true).visible);
    // gamescope or DXVK limits the session: any fps_limit in user/base
    // config is stripped so two limiters never run simultaneously.
    let other = initial_state(USER, false, None, false);
    assert_eq!(other.fps_limit, None);
    assert!(!other.limits);
    let file = session_config(USER, other);
    assert!(!file.contains("fps_limit="));
    assert_eq!(parse_state(&file), Some(other));
    assert!(!parse_state(&file).unwrap().limits);
}

#[test]
fn a_variable_without_read_cfg_carries_the_options() {
    assert!(env_only(Some("fps,frametime")));
    assert!(!env_only(Some("read_cfg,fps")));
    assert!(!env_only(Some("\"read_cfg\"")));
    assert!(!env_only(None));
    assert!(!env_only(Some("  ")));
    let state = MangoState {
        visible: false,
        fps_limit: Some(75),
        limits: true,
    };
    assert_eq!(
        env_config("\"fps,fps_limit=30,no_display\"", state),
        "fps,fps_limit=75,no_display"
    );
    assert_eq!(
        env_config(
            "full",
            MangoState {
                visible: true,
                ..Default::default()
            }
        ),
        "full"
    );
}

#[test]
fn session_source_survives_overlay_writes_and_syncs_in_place() {
    let state = MangoState {
        visible: true,
        fps_limit: Some(60),
        limits: true,
    };
    let seeded = session_config_with_source(
        "legacy_layout=false\npreset=3,4,1,2\nposition=top-left\n",
        state,
        Some("global"),
    );
    assert_eq!(parse_source(&seeded), Some("global"));
    assert_eq!(parse_state(&seeded), Some(state));

    // Rewriting with the same source preserves it and updates base lines.
    let hidden = MangoState {
        visible: false,
        fps_limit: Some(90),
        limits: false,
    };
    let after_overlay = session_config_with_source(&seeded, hidden, parse_source(&seeded));
    assert_eq!(parse_source(&after_overlay), Some("global"));
    assert_eq!(parse_state(&after_overlay), Some(hidden));
    assert!(after_overlay.contains("preset=3,4,1,2"));
}

#[test]
fn timing_overrides_inject_vsync_and_pacing_before_marker() {
    for method in [
        irori_settings_schema::FpsLimitMethod::Early,
        irori_settings_schema::FpsLimitMethod::Late,
    ] {
        let applied = apply_timing_overrides(
            "# Written by Irori\nposition=top-left\n# irori\nno_display\n",
            method,
            irori_settings_schema::HudVsync::Mailbox,
        );
        assert!(applied.contains("vsync=2\ngl_vsync=0\n"));
        assert!(applied.contains("# irori\nno_display\n"));
        assert_eq!(
            applied.contains("fps_limit_method=early"),
            method == irori_settings_schema::FpsLimitMethod::Early
        );
    }
}

#[test]
fn managed_file_state_round_trips_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("global.conf");
    std::fs::write(&file, "legacy_layout=false\npreset=1\n").unwrap();
    assert_eq!(
        read_managed_file(&file),
        Some(MangoState {
            visible: true,
            fps_limit: None,
            limits: true,
        })
    );
    let updated = MangoState {
        visible: false,
        fps_limit: Some(60),
        limits: true,
    };
    write_managed_file_state(&file, updated).unwrap();
    let body = std::fs::read_to_string(&file).unwrap();
    assert!(body.contains("fps_limit=60"));
    assert!(body.contains("no_display"));
    assert_eq!(read_managed_file(&file), Some(updated));
}
