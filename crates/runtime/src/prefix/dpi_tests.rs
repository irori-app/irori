use std::path::PathBuf;

use irori_core::WineKind;
use irori_settings_schema::{AppSettings, GameSettings, OpContext, WineInstallation};

use super::*;
use crate::prefix::WineContext;

#[test]
fn normalize_dpi_handles_zero_steps_and_bounds() {
    assert_eq!(normalize_dpi(0), None);
    assert_eq!(normalize_dpi(1), Some(MIN_WINE_DPI));
    assert_eq!(normalize_dpi(72), Some(MIN_WINE_DPI));
    for &step in WINE_DPI_STEPS {
        assert_eq!(normalize_dpi(step), Some(step));
    }
    assert_eq!(normalize_dpi(480), Some(MAX_WINE_DPI));
    assert_eq!(normalize_dpi(960), Some(MAX_WINE_DPI));
}

#[test]
fn scale_factor_and_chromium_flag_format_cleanly() {
    assert_eq!(scale_factor_for_dpi(0), None);
    assert_eq!(chromium_scale_factor_arg(0), None);

    let cases = [
        (96, 1.0, "--force-device-scale-factor=1"),
        (120, 1.25, "--force-device-scale-factor=1.25"),
        (144, 1.5, "--force-device-scale-factor=1.5"),
        (168, 1.75, "--force-device-scale-factor=1.75"),
        (192, 2.0, "--force-device-scale-factor=2"),
        (216, 2.25, "--force-device-scale-factor=2.25"),
        (240, 2.5, "--force-device-scale-factor=2.5"),
        (48, 1.0, "--force-device-scale-factor=1"),
        (999, 5.0, "--force-device-scale-factor=5"),
    ];
    for (dpi, expected_factor, expected_arg) in cases {
        let factor = scale_factor_for_dpi(dpi).unwrap();
        assert!(
            (factor - expected_factor).abs() < 1e-9,
            "dpi={dpi}: got {factor}, want {expected_factor}"
        );
        assert_eq!(
            chromium_scale_factor_arg(dpi).as_deref(),
            Some(expected_arg),
            "dpi={dpi}"
        );
    }
}

#[test]
fn append_chromium_scale_factor_arg_is_opt_in_and_non_duplicating() {
    let mut args = vec!["--in-process-gpu".to_string()];
    assert!(!append_chromium_scale_factor_arg(&mut args, 0));
    assert_eq!(args, vec!["--in-process-gpu"]);

    assert!(append_chromium_scale_factor_arg(&mut args, 144));
    assert_eq!(
        args,
        vec!["--in-process-gpu", "--force-device-scale-factor=1.5"]
    );

    // Calling again does not duplicate the flag even with a different DPI.
    assert!(!append_chromium_scale_factor_arg(&mut args, 192));
    assert_eq!(
        args,
        vec!["--in-process-gpu", "--force-device-scale-factor=1.5"]
    );

    // Respects a user-supplied two-token or mixed-case flag too.
    let mut split_args = vec![
        "--Force-Device-Scale-Factor".to_string(),
        "1.75".to_string(),
    ];
    assert!(!append_chromium_scale_factor_arg(&mut split_args, 192));
    assert_eq!(split_args.len(), 2);
}

#[test]
fn parses_user_and_system_log_pixels_across_wine_reg_variants() {
    let user_reg = "WINE REGISTRY Version 2\r\n\
        ;; All keys relative to \\\\User\\\\S-1-5-21\r\n\
        \r\n\
        [Control Panel\\\\Desktop\\\\WindowMetrics] 1700000000\r\n\
        \"LogPixels\"=dword:000000ff\r\n\
        \r\n\
        [Control Panel\\\\Desktop] 1700000001\r\n\
        #time=1da1234567890\r\n\
        \"CursorBlinkRate\"=\"530\"\r\n\
        \"LogPixels\"=dword:00000090\r\n\
        \r\n\
        [Software\\\\Wine\\\\Explorer] 1700000002\r\n\
        \"LogPixels\"=dword:00000060\r\n";
    assert_eq!(user_log_pixels_in(user_reg), Some(144));

    let system_reg = "WINE REGISTRY Version 2\n\
        \n\
        [System\\\\CurrentControlSet\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1700000003\n\
        #time=1da9876543210\n\
        \"FIXEDFON.FON\"=\"vgafix.fon\"\n\
        \"logpixels\"=DWORD:000000c0\n";
    assert_eq!(system_log_pixels_in(system_reg), Some(192));

    // Real Wine writes resolved symlink targets (`ControlSet001`, `ControlSet002`, ...) to system.reg.
    let control_set_001 = "WINE REGISTRY Version 2\n\
        \n\
        [System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1700000004\n\
        #time=1da9876543210\n\
        \"LogPixels\"=dword:00000090\n";
    assert_eq!(system_log_pixels_in(control_set_001), Some(144));
    let control_set_002 = "[System\\\\ControlSet002\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1\n\
        \"LogPixels\"=dword:00000078\n";
    assert_eq!(system_log_pixels_in(control_set_002), Some(120));
    assert_eq!(
        system_log_pixels_in(
            "[System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts\\\\Sub] 1\n\
             \"LogPixels\"=dword:00000090\n"
        ),
        None
    );
    assert_eq!(
        system_log_pixels_in(
            "[System\\\\ControlSetABC\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1\n\
             \"LogPixels\"=dword:00000090\n"
        ),
        None
    );

    // Unrelated sections, missing keys, non-dword values, and malformed hex return None.
    assert_eq!(user_log_pixels_in(""), None);
    assert_eq!(
        user_log_pixels_in("[Control Panel\\\\Desktop] 1\n\"LogPixels\"=\"144\"\n"),
        None
    );
    assert_eq!(
        user_log_pixels_in("[Control Panel\\\\Desktop] 1\n\"LogPixels\"=dword:zzzz\n"),
        None
    );
    assert_eq!(
        system_log_pixels_in("[Control Panel\\\\Desktop] 1\n\"LogPixels\"=dword:00000090\n"),
        None
    );
}

#[test]
fn dpi_reg_document_formats_both_hives_as_regedit4_dwords() {
    let doc = dpi_reg_document(144);
    assert!(doc.starts_with("REGEDIT4\n\n"));
    assert!(
        doc.contains("[HKEY_CURRENT_USER\\Control Panel\\Desktop]\n\"LogPixels\"=dword:00000090\n")
    );
    assert!(doc.contains(
        "[HKEY_LOCAL_MACHINE\\System\\CurrentControlSet\\Hardware Profiles\\Current\\Software\\Fonts]\n\"LogPixels\"=dword:00000090\n"
    ));

    // Clamps out-of-range inputs when called directly.
    assert!(dpi_reg_document(10).contains("\"LogPixels\"=dword:00000060\n"));
    assert!(dpi_reg_document(999).contains("\"LogPixels\"=dword:000001e0\n"));
}

#[tokio::test]
async fn apply_wine_dpi_is_noop_when_zero_or_crossover() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppSettings::default();
    let settings = GameSettings::default();
    let ctx = OpContext::detached();

    let missing_wine = WineInstallation {
        bin: dir.path().join("does-not-exist").display().to_string(),
        name: "Missing".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let wc = WineContext::new(missing_wine, dir.path().join("pfx"), false, PathBuf::new());
    apply_wine_dpi(&app, &settings, &wc, 0, &ctx)
        .await
        .expect("dpi 0 must be a zero-spawn no-op");

    let crossover = WineInstallation {
        bin: dir.path().join("does-not-exist").display().to_string(),
        name: "CrossOver".into(),
        kind: WineKind::Crossover,
        ..Default::default()
    };
    let cx_wc = WineContext::new(crossover, dir.path().join("bottle"), false, PathBuf::new());
    apply_wine_dpi(&app, &settings, &cx_wc, 144, &ctx)
        .await
        .expect("CrossOver must be skipped");
}

#[tokio::test]
async fn apply_wine_dpi_skips_when_flat_and_proton_registries_already_match() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppSettings::default();
    let settings = GameSettings::default();
    let ctx = OpContext::detached();

    let user_144 = "[Control Panel\\\\Desktop] 1700000000\n\"LogPixels\"=dword:00000090\n";
    let sys_144 = "[System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1700000000\n\"LogPixels\"=dword:00000090\n";

    // Flat Wine/umu prefix.
    let flat = dir.path().join("flat");
    std::fs::create_dir_all(&flat).unwrap();
    std::fs::write(flat.join("user.reg"), user_144).unwrap();
    std::fs::write(flat.join("system.reg"), sys_144).unwrap();
    let missing_wine = WineInstallation {
        bin: dir.path().join("never-spawned").display().to_string(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let flat_wc = WineContext::new(missing_wine, flat, false, PathBuf::new());
    apply_wine_dpi(&app, &settings, &flat_wc, 144, &ctx)
        .await
        .expect("matching flat prefix should skip regedit");

    // Direct Proton prefix (`<prefix>/pfx`).
    let proton_root = dir.path().join("proton");
    let proton_pfx = proton_root.join("pfx");
    std::fs::create_dir_all(&proton_pfx).unwrap();
    std::fs::write(
        proton_pfx.join("user.reg"),
        "[Control Panel\\\\Desktop] 1\n\"LogPixels\"=dword:000000c0\n",
    )
    .unwrap();
    std::fs::write(
        proton_pfx.join("system.reg"),
        "[System\\\\CurrentControlSet\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1\n\"LogPixels\"=dword:000000c0\n",
    )
    .unwrap();
    let missing_proton = WineInstallation {
        bin: dir
            .path()
            .join("never-spawned-proton")
            .display()
            .to_string(),
        name: "Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    let proton_wc = WineContext::new(missing_proton, proton_root, false, PathBuf::new());
    apply_wine_dpi(&app, &settings, &proton_wc, 192, &ctx)
        .await
        .expect("matching direct Proton prefix should skip regedit");
}

#[tokio::test]
async fn apply_wine_dpi_tolerates_non_utf8_bytes_in_registry_files() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("cjk-prefix");
    std::fs::create_dir_all(&prefix).unwrap();

    // Simulate legacy GBK/non-UTF-8 bytes in unrelated keys (common in CJK prefixes such as TapTap CN).
    let mut user_bytes = b"WINE REGISTRY Version 2\n\n[Software\\\\TapTap] 1\n\"Name\"=\"".to_vec();
    user_bytes.extend_from_slice(&[0xc4, 0xe3, 0xba, 0xc3, 0x80, 0xff]);
    user_bytes
        .extend_from_slice(b"\"\n\n[Control Panel\\\\Desktop] 2\n\"LogPixels\"=dword:00000090\n");
    std::fs::write(prefix.join("user.reg"), user_bytes).unwrap();

    let mut sys_bytes = b"WINE REGISTRY Version 2\n\n[Software\\\\Other] 1\n\"Raw\"=\"".to_vec();
    sys_bytes.extend_from_slice(&[0xfe, 0xff, 0x91, 0x82]);
    sys_bytes.extend_from_slice(
        b"\"\n\n[System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 2\n\"LogPixels\"=dword:00000090\n",
    );
    std::fs::write(prefix.join("system.reg"), sys_bytes).unwrap();

    let missing_wine = WineInstallation {
        bin: dir.path().join("never-spawned").display().to_string(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let wc = WineContext::new(missing_wine, prefix, false, PathBuf::new());
    apply_wine_dpi(
        &AppSettings::default(),
        &GameSettings::default(),
        &wc,
        144,
        &OpContext::detached(),
    )
    .await
    .expect("non-UTF-8 bytes outside LogPixels must not break idempotency");
}

#[cfg(unix)]
#[tokio::test]
async fn apply_wine_dpi_imports_reg_once_and_becomes_idempotent() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(prefix.join("drive_c/windows/temp")).unwrap();
    std::fs::write(
        prefix.join("user.reg"),
        "WINE REGISTRY Version 2\n\n[Control Panel\\\\Desktop] 1\n\"CursorBlinkRate\"=\"530\"\n\"LogPixels\"=dword:00000060\n",
    )
    .unwrap();
    std::fs::write(
        prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n\n[System\\\\CurrentControlSet\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1\n\"LogPixels\"=dword:00000060\n",
    )
    .unwrap();

    let count_file = dir.path().join("invocations.log");
    let captured_reg = dir.path().join("captured.reg");
    let fake_wine = dir.path().join("fake-wine.sh");
    let script = format!(
        "#!/bin/sh\n\
         printf '%s\\n' \"$*\" >> \"{}\"\n\
         reg_name=\"$(basename \"$(printf '%s' \"$3\" | tr '\\\\' '/')\")\"\n\
         cp \"$WINEPREFIX/drive_c/windows/temp/$reg_name\" \"{}\"\n\
         cat > \"$WINEPREFIX/user.reg\" <<'EOF'\n\
         WINE REGISTRY Version 2\n\
         [Control Panel\\\\Desktop] 2\n\
         \"CursorBlinkRate\"=\"530\"\n\
         \"LogPixels\"=dword:00000090\n\
         EOF\n\
         cat > \"$WINEPREFIX/system.reg\" <<'EOF'\n\
         WINE REGISTRY Version 2\n\
         [System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 2\n\
         \"LogPixels\"=dword:00000090\n\
         EOF\n",
        count_file.display(),
        captured_reg.display(),
    );
    std::fs::write(&fake_wine, script).unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake_wineserver = dir.path().join("fake-wineserver.sh");
    std::fs::write(&fake_wineserver, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();

    let wine = WineInstallation {
        bin: fake_wine.display().to_string(),
        name: "Fake Wine".into(),
        kind: WineKind::Wine,
        wineserver: Some(fake_wineserver.display().to_string()),
        ..Default::default()
    };
    let wc = WineContext::new(wine, prefix.clone(), false, PathBuf::new());
    let app = AppSettings::default();
    let settings = GameSettings {
        wine_dpi: 144,
        ..Default::default()
    };
    let ctx = OpContext::detached();

    // First call imports the REGEDIT4 document and updates both registry files.
    apply_wine_dpi(&app, &settings, &wc, 144, &ctx)
        .await
        .expect("first apply should succeed");
    let reg_text = std::fs::read_to_string(&captured_reg).unwrap();
    assert_eq!(reg_text, dpi_reg_document(144));
    let calls_after_first = std::fs::read_to_string(&count_file).unwrap();
    assert_eq!(calls_after_first.lines().count(), 1);
    assert!(calls_after_first.contains("regedit /S C:\\windows\\temp\\irori-"));
    // Unrelated keys remain intact.
    assert!(
        std::fs::read_to_string(prefix.join("user.reg"))
            .unwrap()
            .contains("\"CursorBlinkRate\"=\"530\"")
    );

    // Second call with the same DPI skips regedit completely.
    apply_wine_dpi(&app, &settings, &wc, 144, &ctx)
        .await
        .expect("second apply should be an idempotent no-op");
    let calls_after_second = std::fs::read_to_string(&count_file).unwrap();
    assert_eq!(calls_after_second.lines().count(), 1);
}

#[test]
fn dpi_cache_requires_aged_mtime_and_detects_same_length_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx");
    std::fs::create_dir_all(&prefix).unwrap();

    let write_dpi = |hex: &str| {
        std::fs::write(
            prefix.join("user.reg"),
            format!("[Control Panel\\\\Desktop] 1\n\"LogPixels\"=dword:{hex}\n"),
        )
        .unwrap();
        std::fs::write(
            prefix.join("system.reg"),
            format!(
                "[System\\\\ControlSet001\\\\Hardware Profiles\\\\Current\\\\Software\\\\Fonts] 1\n\"LogPixels\"=dword:{hex}\n"
            ),
        )
        .unwrap();
    };

    // Fresh files (mtime within 2s of `now`) must NOT populate the cache.
    write_dpi("00000060"); // 96 DPI
    let now = SystemTime::now();
    assert!(prefix_matches_dpi_at(&prefix, 96, now));
    assert!(!DPI_CACHE.lock().contains_key(&prefix));

    // Same-length overwrite (96 -> 120, both 8 hex digits) within 2s is detected immediately.
    write_dpi("00000078"); // 120 DPI
    assert!(!prefix_matches_dpi_at(&prefix, 96, now));
    assert!(prefix_matches_dpi_at(&prefix, 120, now));

    // Once mtime is strictly older than 2s (`now + 10s`), the match populates the cache.
    let future = now + Duration::from_secs(10);
    assert!(prefix_matches_dpi_at(&prefix, 120, future));
    assert!(DPI_CACHE.lock().contains_key(&prefix));

    // Explicit invalidation clears the cached entry.
    invalidate_dpi_cache(&prefix);
    assert!(!DPI_CACHE.lock().contains_key(&prefix));
}

#[test]
fn dpi_check_short_circuits_on_user_reg_mismatch_without_system_reg() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx");
    std::fs::create_dir_all(&prefix).unwrap();

    std::fs::write(
        prefix.join("user.reg"),
        "[Control Panel\\\\Desktop] 1\n\"LogPixels\"=dword:00000060\n",
    )
    .unwrap();
    // Place a directory where system.reg would be; if user.reg matches it would fail to open,
    // while on user.reg mismatch it must short-circuit cleanly and return false.
    std::fs::create_dir_all(prefix.join("system.reg")).unwrap();

    assert!(!prefix_matches_dpi_at(&prefix, 144, SystemTime::now()));
}
