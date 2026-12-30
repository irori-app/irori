use super::*;
use irori_settings_schema::WineInstallation;

#[test]
fn dir_command_sets_cwd_and_compat_mounts_outside_home() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Setup.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let wc = WineContext::new(
        WineInstallation {
            bin: "/p/GE/proton".into(),
            kind: WineKind::Proton,
            name: "GE-Proton".into(),
            ..Default::default()
        },
        "/pfx".into(),
        false,
        PathBuf::new(),
    );
    let cmd = build_dir_command(
        vec![exe.to_string_lossy().into_owned()],
        &wc,
        Some(Path::new("/home/someone")),
    );
    assert!(cmd.detach);
    assert_eq!(cmd.cwd.as_deref(), Some(dir.path()));
    #[cfg(unix)]
    {
        let expected_mount = dir.path().to_string_lossy();
        assert_eq!(
            cmd.env.get("STEAM_COMPAT_MOUNTS").map(String::as_str),
            Some(expected_mount.as_ref())
        );
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn direct_proton_prefix_disables_umu_automatically() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("proton-pfx");
    std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
    std::fs::write(prefix.join("pfx/system.reg"), "").unwrap();

    let proton_bin = dir.path().join("proton");
    std::fs::write(&proton_bin, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&proton_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let app = AppSettings::default();
    let settings = GameSettings {
        wine_version: WineInstallation {
            bin: proton_bin.to_string_lossy().into_owned(),
            kind: WineKind::Proton,
            name: "Test Proton".into(),
            ..Default::default()
        },
        disable_umu: false,
        ..Default::default()
    };

    let wc = wine_context_for_prefix(
        &app,
        &settings,
        prefix.clone(),
        &OpContext::detached(),
        false,
    )
    .await
    .unwrap();
    assert!(
        !wc.uses_umu,
        "direct Proton pfx/ layout must not enable umu"
    );
    assert_eq!(wc.prefix, prefix);
}
