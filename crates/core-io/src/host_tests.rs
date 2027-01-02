use super::*;

fn argv(spec: &CommandSpec) -> Vec<String> {
    std::iter::once(spec.program.to_string_lossy().into_owned())
        .chain(spec.args.iter().map(|a| a.to_string_lossy().into_owned()))
        .collect()
}

#[test]
fn wraps_a_command_for_the_host() {
    let mut spec = CommandSpec::new("/usr/bin/ludusavi")
        .args(["backup", "--api"])
        .env("LANG", "de_DE.UTF-8")
        .cwd("/home/u/Games");
    spec.env_remove.push("LD_PRELOAD".into());
    let wrapped = flatpak_spawn(spec, true);
    assert_eq!(
        argv(&wrapped),
        [
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--directory=/home/u/Games",
            "--env=LANG=de_DE.UTF-8",
            "--unset-env=LD_PRELOAD",
            "/usr/bin/ludusavi",
            "backup",
            "--api",
        ]
    );
    // The variables travel as options, not on flatpak-spawn itself.
    assert!(wrapped.env.is_empty());
    assert!(wrapped.cwd.is_none());

    let plain = flatpak_spawn(CommandSpec::new("steam").arg("-applaunch"), false);
    assert_eq!(
        argv(&plain),
        ["flatpak-spawn", "--host", "steam", "-applaunch"]
    );
}

#[test]
fn flatpak_spawn_merges_existing_host_wrapper_without_double_wrapping() {
    let mut spec = CommandSpec::new("flatpak-spawn")
        .args([
            "--host",
            "--watch-bus",
            "--unset-env=MANGOHUD",
            "--env=FOO=1",
            "/usr/bin/gamescope",
            "-f",
            "--",
            "flatpak",
            "run",
            "com.hypixel.HytaleLauncher",
        ])
        .cwd("/home/u")
        .env("FOO", "1")
        .env("BAR", "2");
    spec.env_remove.push("MANGOHUD".into());
    spec.env_remove.push("LD_PRELOAD".into());
    spec.env_remove.push("LD_PRELOAD".into());

    let merged = flatpak_spawn(spec, true);
    assert_eq!(
        argv(&merged),
        [
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--unset-env=MANGOHUD",
            "--env=FOO=1",
            "--directory=/home/u",
            "--env=BAR=2",
            "--unset-env=LD_PRELOAD",
            "/usr/bin/gamescope",
            "-f",
            "--",
            "flatpak",
            "run",
            "com.hypixel.HytaleLauncher",
        ]
    );
    assert!(merged.cwd.is_none());
    assert!(merged.env.is_empty());
    assert!(merged.env_remove.is_empty());
}

#[test]
fn flatpak_spawn_syncs_watch_bus_and_preserves_target_args() {
    let with_watch = CommandSpec::new("flatpak-spawn").args([
        "--host",
        "--watch-bus",
        "/usr/bin/gamescope",
        "--",
        "app",
        "--watch-bus",
    ]);
    let detached = flatpak_spawn(with_watch, false);
    assert_eq!(
        argv(&detached),
        [
            "flatpak-spawn",
            "--host",
            "/usr/bin/gamescope",
            "--",
            "app",
            "--watch-bus",
        ]
    );

    let without_watch =
        CommandSpec::new("flatpak-spawn").args(["--host", "/usr/bin/gamescope", "--", "app"]);
    let tied = flatpak_spawn(without_watch, true);
    assert_eq!(
        argv(&tied),
        [
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "/usr/bin/gamescope",
            "--",
            "app",
        ]
    );
}

#[test]
fn flatpak_spawn_handles_absolute_path_option_terminator_and_spaced_flags() {
    let mut spec = CommandSpec::new("/usr/bin/flatpak-spawn")
        .args([
            "--host",
            "--directory",
            "/existing",
            "--env",
            "FOO=old",
            "--unset-env",
            "BAZ",
            "--",
            "/usr/bin/env",
        ])
        .cwd("/ignored")
        .env("FOO", "new");
    spec.env_remove.push("BAZ".into());

    let merged = flatpak_spawn(spec, true);
    assert_eq!(
        argv(&merged),
        [
            "/usr/bin/flatpak-spawn",
            "--host",
            "--directory",
            "/existing",
            "--env",
            "FOO=old",
            "--unset-env",
            "BAZ",
            "--watch-bus",
            "--env=FOO=new",
            "--",
            "/usr/bin/env",
        ]
    );
    assert!(merged.cwd.is_none());
    assert!(merged.env.is_empty());
    assert!(merged.env_remove.is_empty());
}

#[test]
fn flatpak_spawn_does_not_treat_sandbox_mode_as_host_spawn() {
    let sandbox =
        CommandSpec::new("flatpak-spawn").args(["--sandbox", "--no-network", "/app/bin/worker"]);
    let wrapped = flatpak_spawn(sandbox, false);
    assert_eq!(
        argv(&wrapped),
        [
            "flatpak-spawn",
            "--host",
            "flatpak-spawn",
            "--sandbox",
            "--no-network",
            "/app/bin/worker",
        ]
    );
}

#[test]
fn preferred_command_uses_sandbox_when_host_spawn_is_unavailable() {
    let local = CommandSpec::new("xdg-open").arg("steam://rungameid/620");
    assert_eq!(
        argv(&resolve_preferred_command(local.clone(), false, false)),
        ["xdg-open", "steam://rungameid/620"]
    );
    assert_eq!(
        argv(&resolve_preferred_command(local.clone(), true, false)),
        ["xdg-open", "steam://rungameid/620"]
    );
    assert_eq!(
        argv(&resolve_preferred_command(local, true, true)),
        [
            "flatpak-spawn",
            "--host",
            "xdg-open",
            "steam://rungameid/620"
        ]
    );
}

#[test]
fn reads_the_process_list() {
    let out = "      1 /sbin/init splash\n\
               4242 /home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- hl2.sh\n\
                77 \n\
               garbage line\n";
    let list = parse_ps(out);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].pid, 1);
    assert_eq!(list[0].command_line, "/sbin/init splash");
    assert_eq!(list[1].pid, 4242);
    assert_eq!(
        list[1].args()[..3],
        [
            "/home/u/.local/share/Steam/ubuntu12_32/reaper",
            "SteamLaunch",
            "AppId=440"
        ]
    );
}

#[test]
fn resolves_host_applications_dir_for_flatpak_and_native() {
    let sandbox_data = Path::new("/home/u/.var/app/app.irori.Irori/data");
    let xdg_data = Path::new("/custom/data");
    let home = Path::new("/home/u");

    assert_eq!(
        resolve_host_applications_dir(true, Some(sandbox_data), Some(home)),
        PathBuf::from("/home/u/.local/share/applications")
    );
    assert_eq!(
        resolve_host_applications_dir(false, Some(xdg_data), Some(home)),
        PathBuf::from("/custom/data/applications")
    );
    assert_eq!(
        resolve_host_applications_dir(false, None, Some(home)),
        PathBuf::from("/home/u/.local/share/applications")
    );
    assert_eq!(
        resolve_host_applications_dir(true, Some(sandbox_data), None),
        PathBuf::from("/home/u/.var/app/app.irori.Irori/data/applications")
    );
}

#[test]
fn resolves_host_autostart_dir_for_flatpak_and_native() {
    let sandbox_cfg = Path::new("/home/u/.var/app/app.irori.Irori/config");
    let xdg_cfg = Path::new("/custom/config");
    let home = Path::new("/home/u");

    assert_eq!(
        resolve_host_autostart_dir(true, Some(sandbox_cfg), Some(home)),
        Some(PathBuf::from("/home/u/.config/autostart"))
    );
    assert_eq!(
        resolve_host_autostart_dir(false, Some(xdg_cfg), Some(home)),
        Some(PathBuf::from("/custom/config/autostart"))
    );
    assert_eq!(resolve_host_autostart_dir(false, None, Some(home)), None);
    assert_eq!(
        resolve_host_autostart_dir(true, Some(sandbox_cfg), None),
        None
    );
}

#[test]
fn resolves_flatpak_appimage_override_and_nixos_external_commands() {
    let home = Path::new("/home/alex");
    let nix_wrapped =
        Path::new("/nix/store/0123456789abcdef-irori-unwrapped-1.5.0/bin/.irori-wrapped");
    let nix_unwrapped = Path::new("/nix/store/0123456789abcdef-irori-1.5.0/bin/irori");
    let nix_profile = Path::new("/run/current-system/sw/bin/irori");

    // 1. Explicit IRORI_LAUNCHER override takes top precedence, even if a
    // parent process exported APPIMAGE or FLATPAK_ID.
    assert_eq!(
        resolve_external_command(
            Some("app.irori.Irori"),
            Some("/opt/other/Parent.AppImage"),
            Some("/run/current-system/sw/bin/irori"),
            Some(nix_wrapped),
            Some(nix_profile),
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "/run/current-system/sw/bin/irori".into(),
            args: vec![],
            working_dir: Some(home.to_path_buf()),
        })
    );
    assert_eq!(
        resolve_external_command(
            None,
            Some("/opt/other/Parent.AppImage"),
            Some("steam-run irori"),
            Some(nix_wrapped),
            None,
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "steam-run".into(),
            args: vec!["irori".into()],
            working_dir: Some(home.to_path_buf()),
        })
    );

    // 2. Flatpak comes next when IRORI_LAUNCHER is unset or blank.
    assert_eq!(
        resolve_external_command(
            Some("app.irori.Irori"),
            Some("/home/alex/Irori.AppImage"),
            Some("  "),
            Some(nix_wrapped),
            Some(nix_profile),
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "flatpak".into(),
            args: vec!["run".into(), "app.irori.Irori".into()],
            working_dir: Some(home.to_path_buf()),
        })
    );

    // 3. AppImage comes next and keeps its parent folder as working_dir.
    assert_eq!(
        resolve_external_command(
            Some("  "),
            Some("/home/alex/Apps/Irori.AppImage"),
            None,
            Some(nix_wrapped),
            None,
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "/home/alex/Apps/Irori.AppImage".into(),
            args: vec![],
            working_dir: Some(PathBuf::from("/home/alex/Apps")),
        })
    );

    // 4. NixOS store paths (wrapped or unwrapped, with or without PATH hit) resolve to `irori`.
    for nix_exe in [nix_wrapped, nix_unwrapped] {
        for on_path in [None, Some(nix_profile)] {
            let cmd = resolve_external_command(
                None,
                None,
                None,
                Some(nix_exe),
                on_path,
                Some(home),
                true,
            )
            .unwrap();
            assert_eq!(cmd.program, "irori");
            assert!(cmd.args.is_empty());
            assert_eq!(cmd.working_dir.as_deref(), Some(home));
            assert_eq!(cmd.to_argv(), ["irori"]);
        }
    }

    // 5. Regular Linux binary matching `irori` on PATH resolves to `irori`.
    let usr_bin = Path::new("/usr/bin/irori");
    assert_eq!(
        resolve_external_command(
            None,
            None,
            None,
            Some(usr_bin),
            Some(usr_bin),
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "irori".into(),
            args: vec![],
            working_dir: Some(home.to_path_buf()),
        })
    );

    // 6. Regular Linux binary NOT on PATH keeps its full path and parent dir.
    let local = Path::new("/opt/irori/irori");
    assert_eq!(
        resolve_external_command(
            None,
            None,
            None,
            Some(local),
            Some(usr_bin),
            Some(home),
            true,
        ),
        Some(ExternalCommand {
            program: "/opt/irori/irori".into(),
            args: vec![],
            working_dir: Some(PathBuf::from("/opt/irori")),
        })
    );

    // 7. macOS and Windows keep their current executable path directly.
    let mac_exe = Path::new("/Applications/Irori.app/Contents/MacOS/irori");
    assert_eq!(
        resolve_external_command(
            None,
            None,
            None,
            Some(mac_exe),
            Some(mac_exe),
            Some(home),
            false,
        ),
        Some(ExternalCommand {
            program: "/Applications/Irori.app/Contents/MacOS/irori".into(),
            args: vec![],
            working_dir: Some(PathBuf::from("/Applications/Irori.app/Contents/MacOS")),
        })
    );
    let win_exe = Path::new(r"C:\Program Files\Irori\irori.exe");
    let expected_win_dir = if cfg!(windows) {
        PathBuf::from(r"C:\Program Files\Irori")
    } else {
        home.to_path_buf()
    };
    assert_eq!(
        resolve_external_command(None, None, None, Some(win_exe), None, Some(home), false),
        Some(ExternalCommand {
            program: r"C:\Program Files\Irori\irori.exe".into(),
            args: vec![],
            working_dir: Some(expected_win_dir),
        })
    );
    assert_eq!(
        resolve_external_command(
            None,
            None,
            Some(r#""C:\Program Files\Irori\irori.exe""#),
            Some(win_exe),
            None,
            Some(home),
            false,
        ),
        Some(ExternalCommand {
            program: r"C:\Program Files\Irori\irori.exe".into(),
            args: vec![],
            working_dir: Some(home.to_path_buf()),
        })
    );

    // Missing executable with no overrides returns None.
    assert_eq!(
        resolve_external_command(None, None, None, None, None, Some(home), true),
        None
    );
}

#[cfg(unix)]
#[test]
fn resolves_symlinked_linux_path_match_to_irori() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("opt-irori");
    let link = dir.path().join("irori");
    std::fs::write(&target, b"").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let cmd = resolve_external_command(
        None,
        None,
        None,
        Some(&target),
        Some(&link),
        Some(dir.path()),
        true,
    )
    .unwrap();
    assert_eq!(cmd.program, "irori");
    assert!(cmd.args.is_empty());
    assert_eq!(cmd.working_dir.as_deref(), Some(dir.path()));
}
