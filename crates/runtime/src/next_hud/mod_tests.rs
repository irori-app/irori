use super::*;

#[tokio::test]
#[ignore = "requires installed Next, Vulkan and a desktop session"]
async fn installed_next_cube() -> Result<()> {
    let mut p = irori_settings_schema::MangoHudProfile {
        gpu_stats: true,
        gpu_junction_temp: true,
        gpu_mem_temp: true,
        vram: true,
        frame_timing: true,
        fps: true,
        frametime: true,
        orientation: irori_settings_schema::HudOrientation::Horizontal,
        next_auto_wrap: true,
        gpu_core_clock: true,
        gpu_power: true,
        cpu_stats: true,
        cpu_mhz: true,
        ram: true,
        ..Default::default()
    };
    set_display_size(960, 600);
    let (sender, rx) = std::sync::mpsc::channel();
    let run = live_test(preview_config(&p, Some(60)), rx);
    let change = async move {
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
        p.ungrouped = true;
        sender
            .send(CubeCommand::Profile(
                preview_config(&p, Some(144)),
                "Delete".into(),
            ))
            .unwrap();
        // Keep the sender alive past the previous 300-frame shutdown.
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        sender
            .send(CubeCommand::Toggle)
            .expect("cube closed before stop");
    };
    let (result, ()) = tokio::join!(run, change);
    result
}

#[test]
fn next_values_keep_separate_colors() {
    let mut p = irori_settings_schema::MangoHudProfile {
        gpu_stats: true,
        gpu_temp: true,
        palette: irori_settings_schema::HudColorPalette::Custom,
        ..Default::default()
    };
    p.value_colors.insert("gpu_temp".into(), "12AB34".into());
    p.value_colors.insert("gpu_stats".into(), "56CD78".into());
    let config: serde_json::Value = serde_json::from_str(&super::preview_config(&p, None)).unwrap();
    let rows = config["windows"][0]["table"]["rows"].as_array().unwrap();
    for (name, hex) in [("LOAD", "56CD78"), ("TEMP", "12AB34")] {
        assert!(
            rows.iter()
                .flat_map(|row| row.as_array().unwrap())
                .any(|cell| cell["value"][0] == "GPU"
                    && cell["value"][2] == name
                    && cell["color"] == hex)
        );
    }
}

#[tokio::test]
#[ignore = "uses upstream releases, private D-Bus and Vulkan"]
async fn managed_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let d = temp.path().to_owned();
    let installed = run_in(d.clone(), Action::Install(false), None).await?;
    assert!(installed.current.is_some());
    assert!(!installed.automatic);
    let active = installed.current.clone();
    let mut broken = installed.clone();
    let bad = Version {
        tag: "v0.8.5-rc1".into(),
        digest: "a".repeat(64),
    };
    fs::write(path(&d, &bad)?, b"incomplete")?;
    broken.previous = Some(bad);
    save(&d, &broken)?;
    assert!(run_in(d.clone(), Action::Rollback, None).await.is_err());
    assert_eq!(read(&d)?.current, active);
    assert!(
        run_in(d.clone(), Action::Automatic(true), None)
            .await?
            .automatic
    );
    assert!(
        !run_in(d.clone(), Action::Automatic(false), None)
            .await?
            .automatic
    );
    run_in(
        d.clone(),
        Action::Test,
        Some(preview_config(&Default::default(), Some(60))),
    )
    .await?;
    assert!(run_in(d, Action::Remove, None).await?.current.is_none());
    Ok(())
}

#[test]
fn scheduled_updates_only_advance_rc_versions() {
    let v = |s: &str| Version {
        tag: s.into(),
        digest: "a".repeat(64),
    };
    let a = v("v0.8.5-rc2");
    assert!(advances(&a, &v("v0.8.5-rc10")));
    assert!(!advances(&a, &a));
    assert!(!advances(&a, &v("v0.8.4-rc3")));
    assert!(!advances(&a, &v("v0.9.0-nightly")));
}

#[test]
fn only_beta_with_valid_digest() {
    let release = |prerelease, digest: &str| Release {
        tag_name: "v1-rc1".into(),
        prerelease,
        draft: false,
        assets: vec![Asset {
            name: "MangoHud-1.tar.gz".into(),
            digest: Some(format!("sha256:{digest}")),
            size: 800,
        }],
    };
    assert!(
        newest(vec![
            release(false, &"a".repeat(64)),
            release(true, "broken")
        ])
        .is_err()
    );
    assert!(newest(vec![release(true, &"a".repeat(64))]).is_ok());
}

#[test]
fn state_survives_abandoned_stage() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    let v = |tag: &str| Version {
        tag: tag.into(),
        digest: "a".repeat(64),
    };
    s.activate(v("one"));
    s.activate(v("two"));
    save(dir.path(), &s).unwrap();
    s.activate(v("unfinished"));
    let saved = read(dir.path()).unwrap();
    assert_eq!(saved.current, Some(v("two")));
    assert_eq!(saved.previous, Some(v("one")));
    assert!(!saved.due());
    assert!(
        path(
            dir.path(),
            &Version {
                tag: "".into(),
                digest: "../foo".into()
            }
        )
        .is_err()
    );
}

#[test]
#[ignore = "requires release archive, private D-Bus, Vulkan and X11"]
fn next_vulkan_session() -> Result<()> {
    let source = PathBuf::from(std::env::var_os("IRORI_NEXT_FIXTURES").context("fixtures")?);
    let temp = tempfile::tempdir()?;
    let version = Version {
        tag: "v0.8.5-rc2".into(),
        digest: "84824b820fcc7d286abb1423e56a13724dd2edf07b874c1845d13ba30c1bd3b5".into(),
    };
    fs::copy(source.join("rc2.tar.gz"), path(temp.path(), &version)?)?;
    fs::copy(source.join("yaml.deb"), temp.path().join("yaml.deb"))?;
    save(
        temp.path(),
        &State {
            current: Some(version),
            ..Default::default()
        },
    )?;
    let layer = session::activate(
        temp.path(),
        Some(preview_config(&Default::default(), Some(60))),
        &[],
        None,
        None,
    )?;
    let mut env = crate::env::EnvMap::new();
    session::enable(&mut env, &layer);
    let mut cube = std::process::Command::new("/usr/bin/vkcube")
        .envs(env)
        .env_remove("DISABLE_MANGOHUD_NEXT")
        .args(["--width", "400", "--height", "300", "--c", "120"])
        .spawn()?;
    std::thread::sleep(Duration::from_millis(600));
    let maps = fs::read_to_string(format!("/proc/{}/maps", cube.id()));
    ensure!(cube.wait()?.success(), "vkcube");
    ensure!(maps?.contains("layer-x86_64.so"), "Next layer not loaded");
    Ok(())
}

#[test]
fn next_preserves_layers_and_desktop_bus() {
    let mut vars = crate::env::EnvMap::from([
        ("VK_ADD_IMPLICIT_LAYER_PATH".into(), "/other".into()),
        ("DBUS_SESSION_BUS_ADDRESS".into(), "original".into()),
        ("MANGOHUD".into(), "1".into()),
    ]);
    session::enable(&mut vars, Path::new("/managed"));
    assert_eq!(vars["VK_ADD_IMPLICIT_LAYER_PATH"], "/managed:/other");
    assert_eq!(vars["DBUS_SESSION_BUS_ADDRESS"], "original");
    assert_eq!(vars["MANGOHUD"], "0");
    assert_eq!(vars["MANGOHUD_NEXT"], "1");
}

#[test]
fn steam_hud_fps_limit_respects_game_hud_mode() {
    use irori_settings_schema::{AppSettings, GameHudMode, GameSettings, MangoHudProfile};
    let mut app = AppSettings::default();
    app.hud.mangohud.fps_limit = Some(120);
    let mut game = GameSettings::default();
    game.game_hud.custom_mangohud = Some(MangoHudProfile {
        fps_limit: Some(30),
        ..Default::default()
    });

    game.game_hud.mode = GameHudMode::InheritGlobal;
    assert_eq!(session::steam_hud_fps_limit(&app, &game), Some(120));

    game.game_hud.mode = GameHudMode::Custom;
    assert_eq!(session::steam_hud_fps_limit(&app, &game), Some(30));

    game.game_hud.mode = GameHudMode::Disabled;
    assert_eq!(session::steam_hud_fps_limit(&app, &game), None);
}

#[test]
fn profile_propagates_no_display_and_cap_deterministically() {
    use crate::frame_limit::{FrameLimit, Limiter};
    use irori_settings_schema::{AppSettings, GameSettings, GlobalHudMode};
    let mut app = AppSettings::default();
    app.hud.mode = GlobalHudMode::IroriProfile;
    app.hud.use_next = true;
    let mut game = GameSettings::default();
    let cap = Some(FrameLimit {
        limiter: Limiter::MangoHud,
        fps: 72,
    });

    let raw = session::profile(&app, &game, cap).flatten().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(doc["options"]["fps_limit"], 72);
    assert_eq!(doc["options"]["no_display"], false);

    game.mangohud_hidden = true;
    let hidden_raw = session::profile(&app, &game, cap).flatten().unwrap();
    let hidden_doc: serde_json::Value = serde_json::from_str(&hidden_raw).unwrap();
    assert_eq!(hidden_doc["options"]["fps_limit"], 72);
    assert_eq!(hidden_doc["options"]["no_display"], true);

    game.mangohud_hidden = false;
    let dxvk_raw = session::profile(
        &app,
        &game,
        Some(FrameLimit {
            limiter: Limiter::Dxvk,
            fps: 72,
        }),
    )
    .flatten()
    .unwrap();
    let dxvk_doc: serde_json::Value = serde_json::from_str(&dxvk_raw).unwrap();
    assert_eq!(dxvk_doc["options"]["fps_limit"], 0);
}

#[test]
fn skip_reason_blocks_gamescope_deck_and_sandbox() {
    assert_eq!(session::skip_reason(false, false, false), None);
    assert_eq!(session::skip_reason(true, false, false), Some("Gamescope"));
    assert_eq!(session::skip_reason(false, true, false), Some("Gamescope"));
    assert_eq!(session::skip_reason(false, false, true), Some("Sandbox"));
}

#[test]
fn gpu_env_from_vars_forwards_only_non_empty_gpu_keys() {
    let vars = crate::env::EnvMap::from([
        ("DRI_PRIME".into(), "pci-0000_03_00_0".into()),
        ("MESA_VK_DEVICE_SELECT".into(), "".into()),
        ("VK_ICD_FILENAMES".into(), "/etc/vulkan/radeon.json".into()),
        (
            "VK_DRIVER_FILES".into(),
            "/usr/share/vulkan/icd.d/radeon.json".into(),
        ),
        ("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into()),
        ("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into()),
        ("MANGOHUD_LOG_LEVEL".into(), "debug".into()),
        ("UNRELATED".into(), "ignored".into()),
    ]);
    assert_eq!(
        session::gpu_env_from_vars(&vars),
        vec![
            ("DRI_PRIME".to_owned(), "pci-0000_03_00_0".to_owned()),
            (
                "VK_ICD_FILENAMES".to_owned(),
                "/etc/vulkan/radeon.json".to_owned(),
            ),
            (
                "VK_DRIVER_FILES".to_owned(),
                "/usr/share/vulkan/icd.d/radeon.json".to_owned(),
            ),
            ("__NV_PRIME_RENDER_OFFLOAD".to_owned(), "1".to_owned()),
            ("__GLX_VENDOR_LIBRARY_NAME".to_owned(), "nvidia".to_owned()),
            ("MANGOHUD_LOG_LEVEL".to_owned(), "debug".to_owned()),
        ]
    );
}

#[test]
fn server_isolation_disables_classic_and_next_layers() {
    assert_eq!(
        session::SERVER_ISOLATION_ENV,
        [
            ("DISABLE_MANGOHUD", "1"),
            ("DISABLE_MANGOHUD_NEXT", "1"),
            ("MANGOHUD", "0"),
            ("MANGOHUD_NEXT", "0"),
        ]
    );
}

#[test]
fn stderr_diagnostic_detection_flags_export_and_vulkan_errors() {
    assert!(session::stderr_has_diagnostic_error(
        "[MANGOHUD SERVER] [error] [renderer.cpp:74] renderer: no usable export method"
    ));
    assert!(session::stderr_has_diagnostic_error(
        "No Vulkan device matching renderD129"
    ));
    assert!(session::stderr_has_diagnostic_error(
        "terminate called after throwing an instance of 'std::bad_variant_access'"
    ));
    assert!(!session::stderr_has_diagnostic_error(
        "[MANGOHUD SERVER] [debug] [client.cpp:482] sent fps_limit: 72"
    ));
}

#[test]
fn config_summary_reports_managed_and_user_modes() {
    assert_eq!(session::config_summary(None), "mode=user_config");
    let raw = preview_config(&Default::default(), Some(72));
    let summary = session::config_summary(Some(&raw));
    assert!(summary.contains("mode=managed"));
    assert!(summary.contains("output=inject"));
    assert!(summary.contains("no_display=false"));
    assert!(summary.contains("fps_limit=72"));
}

#[test]
fn drain_bounded_reads_all_bytes_and_caps_retained_output() {
    let payload = "E".repeat(session::MAX_SERVER_STDERR_BYTES + 4096);
    let mut cursor = std::io::Cursor::new(payload.as_bytes());
    let captured = session::drain_bounded(&mut cursor, session::MAX_SERVER_STDERR_BYTES);
    assert_eq!(captured.len(), session::MAX_SERVER_STDERR_BYTES);
    assert_eq!(cursor.position() as usize, payload.len());
}

#[tokio::test]
async fn prepare_launch_with_report_skips_live_next_hud_server() {
    use std::sync::OnceLock;

    use irori_core::{GameId, GameInfo, InstallPlatform, InstalledInfo, Paths, Runner};
    use irori_settings_schema::{AppSettings, GameSettings, GlobalHudMode, OpContext};

    static ISOLATED_HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    let home = ISOLATED_HOME.get_or_init(|| {
        let root = tempfile::tempdir().unwrap();
        Paths::init(Paths::under(root.path()));
        root
    });
    let _ = home.path();

    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("start.sh");
    fs::write(&script, b"#!/bin/sh\nexec true\n").unwrap();
    let id = GameId::new(Runner::Sideload, "prepare-no-next");
    let game = GameInfo {
        app_name: "prepare-no-next".into(),
        title: "Prepare No Next".into(),
        install: Some(InstalledInfo {
            install_path: dir.path().to_string_lossy().into_owned(),
            executable: "start.sh".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut app = AppSettings::default();
    app.hud.mode = GlobalHudMode::IroriProfile;
    app.hud.use_next = true;
    let gs = GameSettings::default();
    let target = crate::Target {
        id: &id,
        game: &game,
        platform: InstallPlatform::Linux,
    };

    let (le, _) = crate::prepare_launch_with_report(&app, &gs, target, &OpContext::detached())
        .await
        .unwrap();
    assert_ne!(
        le.env.get("MANGOHUD_NEXT").map(String::as_str),
        Some("1"),
        "standalone Prepare must not start a live MangoHud Next server"
    );
    assert!(
        !le.env
            .get("VK_ADD_IMPLICIT_LAYER_PATH")
            .is_some_and(|v| v.contains("mangohud-next-preview")),
        "standalone Prepare must not stage a MangoHud Next layer dir"
    );
}

#[test]
fn parse_dbus_bool_handles_valid_and_invalid_replies() {
    assert!(session::parse_dbus_bool("b true").unwrap());
    assert!(!session::parse_dbus_bool("  b false\n").unwrap());
    assert!(session::parse_dbus_bool("u 1").is_err());
}

#[test]
fn parse_clients_count_reads_dbus_json_payload() {
    assert_eq!(
        session::parse_clients_count(r#"s "{\"clients\":[]}""#),
        Some(0)
    );
    assert_eq!(
        session::parse_clients_count(r#"s "{\"clients\":[{\"pid\":42},{\"pid\":99}]}""#),
        Some(2)
    );
    assert_eq!(session::parse_clients_count("s \"not-json\""), None);
    assert_eq!(session::parse_clients_count("b false"), None);
}

#[test]
fn toggle_shortcut_respects_custom_mode_and_default_fallback() {
    use irori_settings_schema::{AppSettings, GameHudMode, GameSettings, MangoHudProfile};
    let mut app = AppSettings::default();
    app.hud.mangohud.toggle_hud = "  ".into();
    let mut game = GameSettings::default();
    assert_eq!(
        session::toggle_shortcut(&app, &game),
        irori_settings_schema::hud::DEFAULT_TOGGLE_HUD
    );

    app.hud.mangohud.toggle_hud = "F11".into();
    assert_eq!(session::toggle_shortcut(&app, &game), "F11");

    game.game_hud.mode = GameHudMode::Custom;
    game.game_hud.custom_mangohud = Some(MangoHudProfile {
        toggle_hud: "Shift_R+F12".into(),
        ..Default::default()
    });
    assert_eq!(session::toggle_shortcut(&app, &game), "Shift_R+F12");
}
