use std::path::{Path, PathBuf};

use super::*;

#[test]
fn bwrap_argv_uses_fixed_mountpoint_outside_tmp_and_binds_nixos_paths() {
    let appimage_bin = Path::new("/tmp/.mount_IroriXYZ123/usr/bin/irori-ext-host");
    let root_entries = vec![
        LinuxRootEntry::Dir("usr".into()),
        LinuxRootEntry::Symlink {
            name: "lib".into(),
            target: "usr/lib".into(),
        },
        LinuxRootEntry::Dir("lib64".into()),
        LinuxRootEntry::Dir("etc".into()),
        LinuxRootEntry::Dir(".host-etc".into()),
        LinuxRootEntry::Dir("nix".into()),
        LinuxRootEntry::Dir("home".into()), // must never be bound
    ];

    let args = build_bwrap_args(appimage_bin, &root_entries, true);

    assert!(args.contains(&"--unshare-all".to_string()));
    assert!(args.contains(&"--unshare-user".to_string()));
    assert!(args.contains(&"--die-with-parent".to_string()));
    assert!(args.contains(&"--new-session".to_string()));
    assert!(args.contains(&"--clearenv".to_string()));
    assert!(args.contains(&"--disable-userns".to_string()));
    assert!(args.windows(2).any(|w| w == ["--tmpfs", "/tmp"]));

    // NixOS buildFHSEnv paths bound read-only when present.
    assert!(
        args.windows(3)
            .any(|w| w == ["--ro-bind", "/.host-etc", "/.host-etc"])
    );
    assert!(args.windows(3).any(|w| w == ["--ro-bind", "/nix", "/nix"]));

    // Home directory must never be exposed.
    assert!(!args.iter().any(|a| a.contains("/home")));

    // Fixed mountpoint is outside /tmp, avoiding AppImage /tmp/.mount_Irori conflict.
    assert!(!BWRAP_WORKER_MOUNTPOINT.starts_with("/tmp"));
    assert!(args.windows(3).any(|w| {
        w == [
            "--ro-bind",
            "/tmp/.mount_IroriXYZ123/usr/bin/irori-ext-host",
            BWRAP_WORKER_MOUNTPOINT,
        ]
    }));
    assert_eq!(
        args.last().map(String::as_str),
        Some(BWRAP_WORKER_MOUNTPOINT)
    );

    // When --disable-userns is unsupported, flag is omitted cleanly.
    let no_userns = build_bwrap_args(appimage_bin, &root_entries, false);
    assert!(!no_userns.contains(&"--disable-userns".to_string()));
}

#[test]
fn flatpak_spawn_argv_includes_sandbox_no_network_clear_env_and_watch_bus() {
    let bin = Path::new("/app/bin/irori-ext-host");
    let args = build_flatpak_spawn_args(bin);
    assert_eq!(
        args,
        vec![
            "--sandbox",
            "--no-network",
            "--clear-env",
            "--watch-bus",
            "--",
            "/app/bin/irori-ext-host",
        ]
    );
}

#[test]
fn plan_worker_sandbox_selects_platform_profile_and_fallbacks() {
    let bin = Path::new("/opt/irori/irori-ext-host");

    // 1. Linux native with bwrap.
    let linux_bwrap = SandboxProbe {
        target_os: SandboxOs::Linux,
        in_flatpak: false,
        bwrap_path: Some(PathBuf::from("/usr/bin/bwrap")),
        bwrap_supports_disable_userns: true,
        flatpak_spawn_path: None,
        linux_root_entries: vec![LinuxRootEntry::Dir("usr".into())],
    };
    assert!(matches!(
        plan_worker_sandbox(&linux_bwrap, bin),
        SandboxPlan::LinuxBwrap { .. }
    ));

    // 2. Linux native without bwrap -> ProcessHardeningFallback.
    let linux_no_bwrap = SandboxProbe {
        bwrap_path: None,
        ..linux_bwrap.clone()
    };
    assert!(matches!(
        plan_worker_sandbox(&linux_no_bwrap, bin),
        SandboxPlan::ProcessHardeningFallback { .. }
    ));

    // 3. Linux Flatpak with flatpak-spawn.
    let flatpak = SandboxProbe {
        target_os: SandboxOs::Linux,
        in_flatpak: true,
        bwrap_path: None,
        bwrap_supports_disable_userns: false,
        flatpak_spawn_path: Some(PathBuf::from("/usr/bin/flatpak-spawn")),
        linux_root_entries: Vec::new(),
    };
    assert!(matches!(
        plan_worker_sandbox(&flatpak, bin),
        SandboxPlan::LinuxFlatpakSpawn { .. }
    ));

    // 4. Linux Flatpak without flatpak-spawn -> ProcessHardeningFallback.
    let flatpak_no_portal = SandboxProbe {
        flatpak_spawn_path: None,
        ..flatpak
    };
    assert!(matches!(
        plan_worker_sandbox(&flatpak_no_portal, bin),
        SandboxPlan::ProcessHardeningFallback { .. }
    ));

    // 5. Windows -> WindowsRestricted (Low Integrity + JobObject + clean env).
    let win_probe = SandboxProbe {
        target_os: SandboxOs::Windows,
        in_flatpak: false,
        bwrap_path: None,
        bwrap_supports_disable_userns: false,
        flatpak_spawn_path: None,
        linux_root_entries: Vec::new(),
    };
    let win_plan = plan_worker_sandbox(
        &win_probe,
        Path::new(r"C:\Program Files\Irori\irori-ext-host.exe"),
    );
    assert!(matches!(win_plan, SandboxPlan::WindowsRestricted(_)));

    let win_cfg = build_windows_sandbox_config(
        Path::new(r"C:\Program Files\Irori\irori-ext-host.exe"),
        vec![
            ("SYSTEMROOT".into(), r"C:\Windows".into()),
            ("GITHUB_TOKEN".into(), "ghp_secret".into()),
        ],
    );
    win_cfg.validate().unwrap();
    assert!(win_cfg.env.contains_key("SYSTEMROOT"));
    assert!(!win_cfg.env.contains_key("GITHUB_TOKEN"));

    // 6. macOS -> ProcessHardeningFallback.
    let mac_probe = SandboxProbe {
        target_os: SandboxOs::MacOs,
        ..win_probe
    };
    assert!(matches!(
        plan_worker_sandbox(&mac_probe, bin),
        SandboxPlan::ProcessHardeningFallback { .. }
    ));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn spawn_sandboxed_worker_falls_back_to_process_hardening_when_bwrap_fails() {
    use std::os::unix::fs::PermissionsExt as _;
    use tokio::io::AsyncReadExt as _;

    let tmp = tempfile::tempdir().unwrap();
    // Create a stub worker script that prints NoNewPrivs from /proc/self/status.
    let fake_worker = tmp.path().join("irori-ext-host");
    std::fs::write(
        &fake_worker,
        "#!/bin/sh\nwhile IFS= read -r l; do case \"$l\" in NoNewPrivs:*) printf '%s\\n' \"$l\" ;; esac; done < /proc/self/status\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_worker, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Point bwrap at a non-existent binary so spawn fails and triggers fallback.
    let probe = SandboxProbe {
        target_os: SandboxOs::Linux,
        in_flatpak: false,
        bwrap_path: Some(tmp.path().join("missing-bwrap")),
        bwrap_supports_disable_userns: true,
        flatpak_spawn_path: None,
        linux_root_entries: Vec::new(),
    };

    let proc = spawn_sandboxed_worker(&fake_worker, &probe).unwrap();
    let SandboxedProcess::Tokio(mut child) = proc;
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .await
        .unwrap();
    let status = child.wait().await.unwrap();
    assert!(status.success());
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("NoNewPrivs:") && l.trim().ends_with('1')),
        "expected hardened fallback child to have NoNewPrivs: 1, got:\n{stdout}"
    );
}
