use super::*;

fn build(dir: &Path, dll: bool, patch: Option<&str>) -> WineInstallation {
    std::fs::create_dir_all(dir.join("files/lib/wine/x86_64-windows")).unwrap();
    std::fs::write(dir.join("proton"), "#!/usr/bin/env python3\n").unwrap();
    if dll {
        std::fs::write(dir.join(XGAMERUNTIME), b"MZ").unwrap();
    }
    if let Some(patch) = patch {
        std::fs::write(dir.join(PATCH_FILE), patch).unwrap();
    }
    WineInstallation {
        bin: dir.join("proton").to_string_lossy().into_owned(),
        name: "test".into(),
        kind: WineKind::Proton,
        ..Default::default()
    }
}

#[test]
fn only_proton_with_xgameruntime_qualifies() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = build(&tmp.path().join("plain"), false, None);
    assert!(XboxRuntime::inspect(&plain).is_none());
    let wine = WineInstallation {
        kind: WineKind::Wine,
        ..build(&tmp.path().join("wine"), true, None)
    };
    assert!(XboxRuntime::inspect(&wine).is_none());
    let nexus = build(
        &tmp.path().join("nexus"),
        true,
        Some(r#"{"features":["xodus-tcp-bridge-v1","cloud-saves-pr28",3]}"#),
    );
    let runtime = XboxRuntime::inspect(&nexus).unwrap();
    assert!(runtime.has_service_bridge());
    assert!(!runtime.supports_offline());
    assert_eq!(runtime.features.len(), 2);
}

#[test]
fn unreadable_patch_file_means_no_features() {
    let tmp = tempfile::tempdir().unwrap();
    let nexus = build(tmp.path(), true, Some("not json"));
    assert!(XboxRuntime::inspect(&nexus).unwrap().features.is_empty());
}

#[test]
fn package_registration_needs_its_contract_and_programs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    build(root, true, Some(r#"{"packageRegistration":{"schema":1}}"#));
    std::fs::create_dir_all(root.join("files/share/xodus-nexus/compat")).unwrap();
    std::fs::create_dir_all(root.join("files/bin")).unwrap();
    std::fs::write(root.join(PACKAGE_REGISTRATION), b"MZ").unwrap();
    std::fs::write(root.join(WINE_LOADER), b"\x7fELF").unwrap();
    let runtime = || XboxRuntime::at(root).unwrap();
    let registration = runtime().package_registration().unwrap();
    assert_eq!(registration.helper, root.join(PACKAGE_REGISTRATION));
    assert_eq!(registration.wine, root.join(WINE_LOADER));
    // A contract this code does not know.
    std::fs::write(
        root.join(PATCH_FILE),
        r#"{"packageRegistration":{"schema":2}}"#,
    )
    .unwrap();
    assert!(runtime().package_registration().is_none());
    // No contract at all.
    std::fs::write(root.join(PATCH_FILE), r#"{"features":[]}"#).unwrap();
    assert!(runtime().package_registration().is_none());
    // The contract is there but the build lacks the programs.
    std::fs::write(
        root.join(PATCH_FILE),
        r#"{"packageRegistration":{"schema":1}}"#,
    )
    .unwrap();
    std::fs::remove_file(root.join(PACKAGE_REGISTRATION)).unwrap();
    assert!(runtime().package_registration().is_none());
    std::fs::write(root.join(PACKAGE_REGISTRATION), b"MZ").unwrap();
    std::fs::remove_file(root.join(WINE_LOADER)).unwrap();
    assert!(runtime().package_registration().is_none());
}

#[test]
fn launch_env_pins_the_plain_wine_route() {
    let runtime = XboxRuntime {
        root: "/rt".into(),
        features: vec![],
        package_registration_schema: None,
    };
    let env = runtime.launch_env(Path::new("/pfx"));
    assert_eq!(env["UMU_USE_STEAM"], "0");
    assert!(!env["UMU_ID"].is_empty());
    // Joined like the code does, so the test also holds where the
    // separator is `\` (the crate's tests run on Windows too).
    let joined = |p: PathBuf| p.to_string_lossy().into_owned();
    assert_eq!(
        env["STEAM_COMPAT_SHADER_PATH"],
        joined(Path::new("/pfx").join("shadercache"))
    );
    assert_eq!(
        env["MEDIACONV_BLANK_VIDEO_FILE"],
        joined(Path::new("/rt").join("files/share/media").join("blank.mkv"))
    );
    assert_eq!(
        XboxRuntime::windows_path(Path::new("/games/Halo/x.exe")),
        "Z:\\games\\Halo\\x.exe"
    );
}

/// A runtime whose `libnghttp2.dll` holds `dll`, with the patch file's
/// `components` listing `listed` for it, and a prefix with `system32`.
fn runtime_with_nghttp2(
    dir: &Path,
    dll: &[u8],
    listed: Option<&str>,
) -> (XboxRuntime, PathBuf, PathBuf) {
    let root = dir.join("runtime");
    let patch = match listed {
        Some(sum) => format!(
            r#"{{"features":["wine-winhttp-http2-v1"],"components":{{"libnghttp2.dll":"{sum}"}}}}"#
        ),
        None => r#"{"features":[]}"#.into(),
    };
    build(&root, true, Some(&patch));
    std::fs::write(
        root.join(WINE_DLLS).join(DEFAULT_PE).join("libnghttp2.dll"),
        dll,
    )
    .unwrap();
    let prefix = dir.join("compat");
    let system32 = prefix.join("pfx/drive_c/windows/system32");
    std::fs::create_dir_all(&system32).unwrap();
    (XboxRuntime::at(&root).unwrap(), prefix, system32)
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[test]
fn nghttp2_is_copied_into_system32_and_overridden() {
    let tmp = tempfile::tempdir().unwrap();
    let (runtime, prefix, system32) =
        runtime_with_nghttp2(tmp.path(), b"MZ nghttp2", Some(&sha256(b"MZ nghttp2")));
    let overrides = runtime.provision_prefix(&prefix).unwrap();
    assert_eq!(overrides, vec![("libnghttp2", "n")]);
    let target = system32.join("libnghttp2.dll");
    assert_eq!(std::fs::read(&target).unwrap(), b"MZ nghttp2");
    assert!(!system32.join("libnghttp2.dll.irori-backup").exists());
    assert!(!system32.join("libnghttp2.dll.irori-new").exists());

    // Already in place: nothing changes.
    runtime.provision_prefix(&prefix).unwrap();
    assert!(!system32.join("libnghttp2.dll.irori-backup").exists());
}

#[test]
fn a_different_file_is_kept_aside_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (runtime, prefix, system32) = runtime_with_nghttp2(tmp.path(), b"MZ new", None);
    let target = system32.join("libnghttp2.dll");
    let backup = system32.join("libnghttp2.dll.irori-backup");
    std::fs::write(&target, b"MZ the user's").unwrap();
    runtime.provision_prefix(&prefix).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"MZ new");
    assert_eq!(std::fs::read(&backup).unwrap(), b"MZ the user's");

    // A newer build replaces Irori's copy and keeps the user's backup.
    std::fs::write(
        runtime
            .root
            .join(WINE_DLLS)
            .join(DEFAULT_PE)
            .join("libnghttp2.dll"),
        b"MZ newer",
    )
    .unwrap();
    runtime.provision_prefix(&prefix).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"MZ newer");
    assert_eq!(std::fs::read(&backup).unwrap(), b"MZ the user's");
}

#[test]
fn a_wrong_checksum_copies_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (runtime, prefix, system32) =
        runtime_with_nghttp2(tmp.path(), b"MZ tampered", Some(&sha256(b"MZ real")));
    let err = runtime.provision_prefix(&prefix).unwrap_err();
    assert!(format!("{err:#}").contains("checksum"), "{err:#}");
    assert!(!system32.join("libnghttp2.dll").exists());
}

#[test]
fn without_the_file_or_a_prefix_nothing_is_done() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("runtime");
    build(&root, true, None);
    let runtime = XboxRuntime::at(&root).unwrap();
    let prefix = tmp.path().join("compat");
    let system32 = prefix.join("pfx/drive_c/windows/system32");
    std::fs::create_dir_all(&system32).unwrap();
    assert!(runtime.provision_prefix(&prefix).unwrap().is_empty());
    assert!(std::fs::read_dir(&system32).unwrap().next().is_none());

    let (runtime, _, _) = runtime_with_nghttp2(&tmp.path().join("b"), b"MZ", None);
    let fresh = tmp.path().join("fresh");
    assert!(runtime.provision_prefix(&fresh).unwrap().is_empty());
    assert!(!fresh.exists());
}

#[test]
fn arm_builds_name_their_folder_and_checksums() {
    let patch = serde_json::json!({
        "components": {"libnghttp2.dll": "x86"},
        "componentsByArch": {"aarch64-windows": {"libnghttp2.dll": "arm"}},
    });
    let patch = Some(patch);
    assert_eq!(pe_folder(&patch), "aarch64-windows");
    assert_eq!(
        expected_sha256(&patch, "aarch64-windows", "libnghttp2.dll").as_deref(),
        Some("arm")
    );
    let x86 = Some(serde_json::json!({"components": {"libnghttp2.dll": "x86"}}));
    assert_eq!(pe_folder(&x86), DEFAULT_PE);
    assert_eq!(
        expected_sha256(&x86, DEFAULT_PE, "libnghttp2.dll").as_deref(),
        Some("x86")
    );
    assert_eq!(pe_folder(&None), DEFAULT_PE);
}

#[cfg(unix)]
#[test]
fn a_symlink_is_replaced_not_written_through() {
    let tmp = tempfile::tempdir().unwrap();
    let (runtime, prefix, system32) = runtime_with_nghttp2(tmp.path(), b"MZ ours", None);
    let elsewhere = tmp.path().join("other-runtime.dll");
    std::fs::write(&elsewhere, b"MZ other").unwrap();
    std::os::unix::fs::symlink(&elsewhere, system32.join("libnghttp2.dll")).unwrap();
    runtime.provision_prefix(&prefix).unwrap();
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"MZ other");
    assert_eq!(
        std::fs::read(system32.join("libnghttp2.dll")).unwrap(),
        b"MZ ours"
    );
}
