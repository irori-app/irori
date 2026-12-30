use super::*;
use irori_settings_schema::{PROFILE_GAMING_ID, WineInstallation};

#[test]
fn winetricks_log_parsing_merges_proton_and_flat_and_deduplicates() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path();
    std::fs::create_dir_all(prefix.join("pfx")).unwrap();
    std::fs::write(
        prefix.join("pfx/winetricks.log"),
        "# comment\n-q\nvcrun2022\n\nd3dcompiler_47\nVCRUN2022\n",
    )
    .unwrap();
    std::fs::write(
        prefix.join("winetricks.log"),
        "d3dcompiler_47\ncorefonts\n--force\n",
    )
    .unwrap();

    let verbs = read_winetricks_log_sync(prefix);
    assert_eq!(verbs, vec!["vcrun2022", "d3dcompiler_47", "corefonts"]);

    let missing = missing_verbs(&["d3dx9", "vcrun2022", "corefonts", "xact"], &verbs);
    assert_eq!(missing, vec!["d3dx9", "xact"]);
}

#[test]
fn marker_roundtrip_and_existence_guard() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path();
    assert!(!has_prefix_profile_marker(prefix));
    assert!(read_prefix_profile_marker(prefix).is_none());

    let marker = build_marker(
        PROFILE_GAMING_ID,
        vec!["vcrun2022".into(), "corefonts".into(), "VCRUN2022".into()],
    );
    write_prefix_profile_marker(prefix, &marker).unwrap();

    assert!(has_prefix_profile_marker(prefix));
    let loaded = read_prefix_profile_marker(prefix).unwrap();
    assert_eq!(loaded.profile_id, PROFILE_GAMING_ID);
    assert_eq!(loaded.installed_verbs, vec!["vcrun2022", "corefonts"]);
    assert!(!loaded.applied_at.is_empty());
}

#[tokio::test]
async fn configured_profile_skips_when_marker_already_present() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx-existing");
    std::fs::create_dir_all(&prefix).unwrap();
    let marker = build_marker(PROFILE_GAMING_ID, vec!["corefonts".into()]);
    write_prefix_profile_marker(&prefix, &marker).unwrap();

    let app = AppSettings::default();
    let settings = GameSettings {
        prefix_profile: PROFILE_GAMING_ID.into(),
        ..GameSettings::default()
    };
    let wc = WineContext::new(
        WineInstallation {
            bin: "/nonexistent/wine".into(),
            name: "Wine".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        prefix,
        false,
        PathBuf::new(),
    );
    let ctx = OpContext::detached();
    let result = apply_configured_prefix_profile(&app, &settings, &wc, "game", &ctx)
        .await
        .unwrap();
    assert!(
        result.is_none(),
        "marker must prevent duplicate profile runs"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn apply_profile_installs_only_missing_verbs_and_writes_marker() {
    use std::os::unix::fs::PermissionsExt as _;

    use irori_settings_schema::CustomPrefixProfile;

    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(&prefix).unwrap();
    // Pre-populate winetricks.log with vcrun2022 already installed.
    std::fs::write(prefix.join("winetricks.log"), "vcrun2022\n").unwrap();

    let recorded_log = dir.path().join("umu-invocations.txt");
    let fake_umu = dir.path().join("fake-umu");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> \"{}\"\necho \"$2\" >> \"{}/winetricks.log\"\n",
        recorded_log.display(),
        prefix.display()
    );
    std::fs::write(&fake_umu, script).unwrap();
    std::fs::set_permissions(&fake_umu, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut app = AppSettings::default();
    app.prefix_profiles.push(CustomPrefixProfile {
        id: "custom-test".into(),
        name: "Test Pack".into(),
        verbs: vec!["vcrun2022".into(), "d3dx9".into(), "corefonts".into()],
    });
    let settings = GameSettings {
        prefix_profile: "custom-test".into(),
        ..GameSettings::default()
    };
    let wc = WineContext::new(
        WineInstallation {
            bin: fake_umu.to_string_lossy().into_owned(),
            name: "Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        prefix.clone(),
        true,
        fake_umu,
    );
    let steps = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let steps_cb = steps.clone();
    let mut ctx = OpContext::detached();
    ctx.step = std::sync::Arc::new(move |s| steps_cb.lock().push(s.to_string()));

    let report = apply_configured_prefix_profile(&app, &settings, &wc, "app1", &ctx)
        .await
        .unwrap()
        .expect("profile should run on unmarked prefix");

    assert_eq!(report.profile_id, "custom-test");
    assert_eq!(report.skipped_count(), 1);
    assert_eq!(report.installed_count(), 2);
    assert_eq!(report.failed_count(), 0);

    // Verify umu-run winetricks was invoked only for the two missing verbs.
    let invocations = std::fs::read_to_string(&recorded_log).unwrap();
    let lines: Vec<&str> = invocations.lines().collect();
    assert_eq!(lines, vec!["winetricks d3dx9", "winetricks corefonts"]);

    // Verify marker was persisted with all three verbs.
    let marker = read_prefix_profile_marker(&prefix).expect("marker written");
    assert_eq!(marker.profile_id, "custom-test");
    assert_eq!(
        marker.installed_verbs,
        vec!["vcrun2022", "d3dx9", "corefonts"]
    );

    // Second call must skip completely because marker exists.
    let second = apply_configured_prefix_profile(&app, &settings, &wc, "app1", &ctx)
        .await
        .unwrap();
    assert!(second.is_none());
}

#[test]
fn validate_winetricks_arg_rejects_flags_and_paths() {
    assert!(validate_winetricks_arg("vcrun2022").is_ok());
    assert!(validate_winetricks_arg("autostart_winedbg=disabled").is_ok());
    assert!(validate_winetricks_arg("").is_err());
    assert!(validate_winetricks_arg("-q").is_err());
    assert!(validate_winetricks_arg("/tmp/evil.verb").is_err());
    assert!(validate_winetricks_arg("evil.verb").is_err());
    assert!(validate_winetricks_arg("../bad").is_err());
    assert!(validate_winetricks_arg("foo;bar").is_err());
}

#[tokio::test]
async fn checked_winetricks_log_distinguishes_missing_and_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    assert!(checked_winetricks_log(dir.path()).await.unwrap().is_empty());
    std::fs::create_dir(dir.path().join("winetricks.log")).unwrap();
    assert!(checked_winetricks_log(dir.path()).await.is_err());
}
