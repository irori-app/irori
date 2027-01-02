#![allow(clippy::unwrap_used, reason = "unit test helper or assertion")]

use super::*;

fn host() -> HostLayout {
    HostLayout {
        root: vec![
            RootEntry::Symlink("bin".into(), "usr/bin".into()),
            RootEntry::Dir("boot".into()),
            RootEntry::Dir("dev".into()),
            RootEntry::Dir("etc".into()),
            RootEntry::Dir("games".into()),
            RootEntry::Dir("home".into()),
            RootEntry::Symlink("lib64".into(), "usr/lib64".into()),
            RootEntry::Dir("mnt".into()),
            RootEntry::Dir("proc".into()),
            RootEntry::Dir("tmp".into()),
            RootEntry::Dir("usr".into()),
            RootEntry::Dir("var".into()),
        ],
        home: "/home/u".into(),
        runtime_dir: Some("/run/user/1000".into()),
        sockets: vec![
            "/run/user/1000/wayland-0".into(),
            "/run/user/1000/pipewire-0".into(),
        ],
        x11_socket: Some("/tmp/.X11-unix/X1".into()),
        env: vec![
            ("DISPLAY".into(), ":1".into()),
            ("LANG".into(), "de_DE.UTF-8".into()),
        ],
        env_program: None,
        xauthority: Some("/run/user/1000/xauth_x".into()),
        devices: vec![
            "/dev/dri".into(),
            "/dev/input".into(),
            "/dev/nvidia0".into(),
            "/dev/nvidiactl".into(),
            "/dev/hidraw0".into(),
        ],
        resolver_dirs: vec!["/run/systemd/resolve".into()],
        overlay: true,
        disable_userns: true,
    }
}

fn plan(no_network: bool, no_home: bool, kind: SandboxKind) -> SandboxPlan {
    SandboxPlan {
        settings: SandboxSettings {
            no_network,
            no_home,
        },
        kind,
        game_dirs: vec!["/games/Hades".into(), "/home/u/Games/Prefixes/Hades".into()],
        tool_dirs: vec!["/home/u/.local/share/irori/tools/proton/GE-Proton10".into()],
        overlay_dirs: Vec::new(),
        home: "/home/u/.local/share/irori/sandbox/gog/hades".into(),
        gamescope: false,
    }
}

fn args(host: &HostLayout, plan: &SandboxPlan) -> Vec<String> {
    bwrap_args("/usr/bin/bwrap", host, plan)
}

/// Whether `seq` appears in `args` as consecutive items.
fn has(args: &[String], seq: &[&str]) -> bool {
    args.windows(seq.len())
        .any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

fn pos(args: &[String], seq: &[&str]) -> usize {
    args.windows(seq.len())
        .position(|w| w.iter().zip(seq).all(|(a, b)| a == b))
        .unwrap_or_else(|| panic!("{seq:?} not in {args:?}"))
}

#[test]
fn no_network_keeps_the_files_and_drops_the_network() {
    let a = args(&host(), &plan(true, false, SandboxKind::Native));
    assert_eq!(a[0], "/usr/bin/bwrap");
    assert!(has(&a, &["--unshare-net"]));
    assert!(has(&a, &["--bind", "/home/u", "/home/u"]));
    assert!(has(&a, &["--bind", "/games", "/games"]));
    assert!(has(&a, &["--bind", "/mnt", "/mnt"]));
    assert!(has(&a, &["--bind-try", "/run/media", "/run/media"]));
    assert!(
        !has(&a, &["--ro-bind-try", "/run/systemd/resolve"]),
        "no DNS without a network"
    );
    assert_eq!(a.last().map(String::as_str), Some("--"));
}

#[test]
fn no_home_shows_only_the_games_own_folders() {
    let a = args(&host(), &plan(false, true, SandboxKind::Proton));
    assert!(!a.iter().any(|x| x == "--unshare-net"));
    assert!(has(
        &a,
        &[
            "--bind",
            "/home/u/.local/share/irori/sandbox/gog/hades",
            "/home/u"
        ]
    ));
    assert!(!has(&a, &["--bind", "/home/u", "/home/u"]));
    assert!(!has(&a, &["--bind", "/games", "/games"]));
    assert!(!a.iter().any(|x| x == "/mnt" || x == "/boot"));
    assert!(has(&a, &["--bind", "/games/Hades", "/games/Hades"]));
    assert!(has(
        &a,
        &[
            "--ro-bind",
            "/home/u/.local/share/irori/tools/proton/GE-Proton10",
            "/home/u/.local/share/irori/tools/proton/GE-Proton10"
        ]
    ));
    assert!(has(
        &a,
        &[
            "--ro-bind-try",
            "/run/systemd/resolve",
            "/run/systemd/resolve"
        ]
    ));
    // The private home goes first, then what lies inside it.
    let home = pos(
        &a,
        &["--bind", "/home/u/.local/share/irori/sandbox/gog/hades"],
    );
    let prefix = pos(&a, &["--bind", "/home/u/Games/Prefixes/Hades"]);
    assert!(home < prefix);
}

#[test]
fn both_restrictions_together() {
    let a = args(&host(), &plan(true, true, SandboxKind::Native));
    assert!(has(&a, &["--unshare-net"]));
    assert!(has(
        &a,
        &["--bind", "/home/u/.local/share/irori/sandbox/gog/hades"]
    ));
    assert!(!has(&a, &["--bind", "/home/u", "/home/u"]));
}

#[test]
fn the_system_is_read_only_and_scratch_space_private() {
    let a = args(&host(), &plan(true, true, SandboxKind::Native));
    assert!(has(&a, &["--symlink", "usr/bin", "/bin"]));
    assert!(has(&a, &["--symlink", "usr/lib64", "/lib64"]));
    assert!(has(&a, &["--ro-bind", "/usr", "/usr"]));
    assert!(has(&a, &["--ro-bind", "/etc", "/etc"]));
    assert!(has(&a, &["--ro-bind", "/sys", "/sys"]));
    assert!(has(&a, &["--proc", "/proc"]));
    assert!(has(&a, &["--dev", "/dev"]));
    assert!(has(&a, &["--tmpfs", "/tmp"]));
    assert!(has(&a, &["--tmpfs", "/run"]));
    assert!(has(
        &a,
        &["--die-with-parent", "--new-session", "--unshare-pid"]
    ));
    assert!(!a.iter().any(|x| x.starts_with("DBUS_")));
    assert!(!a.iter().any(|x| x.contains("/run/user/1000/bus")));
    assert!(!a.iter().any(|x| x.contains("uinput")));
    assert!(!a.iter().any(|x| x == "--unshare-ipc"), "X11 shared memory");
}

#[test]
fn the_game_starts_from_an_empty_environment() {
    let a = args(&host(), &plan(false, false, SandboxKind::Native));
    let clear = pos(&a, &["--clearenv"]);
    let lang = pos(&a, &["--setenv", "LANG", "de_DE.UTF-8"]);
    let launch = pos(&a, &[LAUNCH_ENV]);
    let sandbox = pos(&a, &["--setenv", "IRORI_SANDBOX", "1"]);
    // Irori's kept variables, then the launch's, then the sandbox's own.
    assert!(clear < lang && lang < launch && launch < sandbox);
    assert!(has(&a, &["--setenv", "DISPLAY", ":1"]));

    // `env -i` starts bubblewrap itself with nothing.
    let h = HostLayout {
        env_program: Some("/usr/bin/env".into()),
        ..host()
    };
    let a = args(&h, &plan(false, false, SandboxKind::Native));
    assert_eq!(a[..3], ["/usr/bin/env", "-i", "/usr/bin/bwrap"]);
}

#[test]
fn devices_display_and_sound_pass_through() {
    let a = args(&host(), &plan(true, true, SandboxKind::Native));
    for dev in [
        "/dev/dri",
        "/dev/input",
        "/dev/nvidia0",
        "/dev/nvidiactl",
        "/dev/hidraw0",
    ] {
        assert!(has(&a, &["--dev-bind-try", dev, dev]), "{dev}");
    }
    assert!(has(&a, &["--perms", "0700", "--dir", "/run/user/1000"]));
    for socket in ["/run/user/1000/wayland-0", "/run/user/1000/pipewire-0"] {
        assert!(has(&a, &["--ro-bind-try", socket, socket]), "{socket}");
    }
    // Only the display the game uses, not every X server's socket.
    assert!(has(
        &a,
        &["--ro-bind", "/tmp/.X11-unix/X1", "/tmp/.X11-unix/X1"]
    ));
    assert!(!has(&a, &["--ro-bind", "/tmp/.X11-unix", "/tmp/.X11-unix"]));
    assert!(has(&a, &["--ro-bind-try", "/run/user/1000/xauth_x"]));
    // The runtime folder exists before the sockets in it.
    assert!(
        pos(&a, &["--dir", "/run/user/1000"])
            < pos(&a, &["--ro-bind-try", "/run/user/1000/wayland-0"])
    );
    assert!(pos(&a, &["--tmpfs", "/tmp"]) < pos(&a, &["--ro-bind", "/tmp/.X11-unix/X1"]));

    let no_x = HostLayout {
        x11_socket: None,
        ..host()
    };
    let a = args(&no_x, &plan(true, true, SandboxKind::Native));
    assert!(!a.iter().any(|x| x.starts_with("/tmp/.X11-unix")));
}

#[test]
fn an_x_cookie_in_the_home_folder_stays_visible() {
    let h = HostLayout {
        xauthority: Some("/home/u/.Xauthority".into()),
        ..host()
    };
    let a = args(&h, &plan(true, true, SandboxKind::Native));
    let home = pos(
        &a,
        &[
            "--bind",
            "/home/u/.local/share/irori/sandbox/gog/hades",
            "/home/u",
        ],
    );
    let cookie = pos(
        &a,
        &[
            "--ro-bind-try",
            "/home/u/.Xauthority",
            "/home/u/.Xauthority",
        ],
    );
    assert!(home < cookie);
}

#[test]
fn mangohud_config_file_is_ro_bound_even_with_no_home() {
    let mut p = plan(true, true, SandboxKind::Native);
    p.tool_dirs
        .push("/home/u/.local/share/irori/mangohud".into());
    p.tool_dirs
        .push("/home/u/.local/share/irori/mangohud/global.conf".into());
    let a = args(&host(), &p);
    let home = pos(
        &a,
        &[
            "--bind",
            "/home/u/.local/share/irori/sandbox/gog/hades",
            "/home/u",
        ],
    );
    let dir = pos(
        &a,
        &[
            "--ro-bind",
            "/home/u/.local/share/irori/mangohud",
            "/home/u/.local/share/irori/mangohud",
        ],
    );
    let file = pos(
        &a,
        &[
            "--ro-bind",
            "/home/u/.local/share/irori/mangohud/global.conf",
            "/home/u/.local/share/irori/mangohud/global.conf",
        ],
    );
    assert!(home < dir && dir < file);
}

#[test]
fn gamescope_gets_its_socket() {
    let mut p = plan(true, true, SandboxKind::Native);
    p.gamescope = true;
    let a = args(&host(), &p);
    assert_eq!(a[0], "/bin/sh");
    assert_eq!(a[3], "irori-sandbox-gamescope");
    assert_eq!(a[4], "/run/user/1000");
    assert!(!a.iter().any(|x| x.contains("wayland-0")));
    assert!(!a.iter().any(|x| x.contains("/tmp/.X11-unix/X1")));
    assert!(has(&a, &["--ro-bind-try", "/run/user/1000/pipewire-0"]));
}

#[test]
fn plain_wine_waits_for_its_wineserver() {
    let a = args(
        &host(),
        &plan(
            true,
            true,
            SandboxKind::Wine {
                wineserver: Some("/usr/bin/wineserver".into()),
            },
        ),
    );
    let dashes = pos(&a, &["--"]);
    assert_eq!(
        &a[dashes + 1..],
        [
            "/bin/sh",
            "-c",
            WAIT_FOR_WINESERVER,
            "irori-sandbox",
            "/usr/bin/wineserver"
        ]
    );
    assert!(has(&a, &["--unshare-user", "--disable-userns"]));
}

#[test]
fn proton_and_native_games_end_at_the_separator() {
    for kind in [
        SandboxKind::Proton,
        SandboxKind::Native,
        SandboxKind::Wine { wineserver: None },
    ] {
        let a = args(&host(), &plan(true, true, kind.clone()));
        assert_eq!(a.last().map(String::as_str), Some("--"), "{kind:?}");
        assert!(has(&a, &["--disable-userns"]), "{kind:?}");
    }
}

#[test]
fn umu_nests_pressure_vessel() {
    let mut p = plan(true, true, SandboxKind::PressureVessel);
    p.overlay_dirs = vec!["/home/u/.local/share/umu".into()];
    let a = args(&host(), &p);
    assert!(!a.iter().any(|x| x == "--disable-userns"));
    assert!(has(&a, &["--setenv", "UMU_RUNTIME_UPDATE", "0"]));
    assert!(has(
        &a,
        &[
            "--overlay-src",
            "/home/u/.local/share/umu",
            "--tmp-overlay",
            "/home/u/.local/share/umu"
        ]
    ));
    assert_eq!(a.last().map(String::as_str), Some("--"));

    // Older bubblewrap: the runtime stays writable rather than broken.
    let old = HostLayout {
        overlay: false,
        disable_userns: false,
        ..host()
    };
    let a = args(&old, &p);
    assert!(has(
        &a,
        &[
            "--bind",
            "/home/u/.local/share/umu",
            "/home/u/.local/share/umu"
        ]
    ));
    assert!(!a.iter().any(|x| x == "--overlay-src"));

    // With the home folder shown, the runtime is reachable anyway.
    let p = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: false,
        },
        ..p
    };
    let a = args(&host(), &p);
    assert!(!a.iter().any(|x| x == "--overlay-src"));
}

#[test]
fn old_bubblewrap_keeps_user_namespaces() {
    let old = HostLayout {
        disable_userns: false,
        ..host()
    };
    let a = args(&old, &plan(true, true, SandboxKind::Proton));
    assert!(!a.iter().any(|x| x == "--disable-userns"));
}

#[test]
fn duplicate_folders_are_bound_once() {
    let mut p = plan(true, true, SandboxKind::Native);
    p.game_dirs.push("/games/Hades".into());
    let a = args(&host(), &p);
    assert_eq!(a.iter().filter(|x| *x == "/games/Hades").count(), 2);
}

#[test]
fn reads_bubblewrap_versions() {
    assert_eq!(parse_version("bubblewrap 0.11.0\n"), Some((0, 11)));
    assert_eq!(parse_version("bubblewrap 0.8.0"), Some((0, 8)));
    assert_eq!(parse_version("nonsense"), None);
}

#[test]
fn probe_command_uses_posix_shell_instead_of_bin_true() {
    let spec = probe_args(Path::new("/run/current-system/sw/bin/bwrap"));
    assert_eq!(spec.program, Path::new("/run/current-system/sw/bin/bwrap"));
    let argv: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(has(
        &argv,
        &["--unshare-pid", "--unshare-net", "--die-with-parent"]
    ));
    assert!(has(&argv, &["--ro-bind", "/", "/", "--proc", "/proc"]));
    assert!(!argv.iter().any(|a| a.ends_with("/true")));
    let dashes = pos(&argv, &["--"]);
    assert_eq!(&argv[dashes + 1..], ["/bin/sh", "-c", ""]);
}

#[test]
fn detects_root_entries_and_devices() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("usr")).unwrap();
    std::os::unix::fs::symlink("usr/bin", dir.path().join("bin")).unwrap();
    std::fs::write(dir.path().join("file"), "").unwrap();
    assert_eq!(
        read_root(dir.path()),
        vec![
            RootEntry::Symlink("bin".into(), "usr/bin".into()),
            RootEntry::Dir("usr".into()),
        ]
    );

    let dev = tempfile::tempdir().unwrap();
    for node in ["nvidia0", "nvidiactl", "hidraw3", "uinput", "sda"] {
        std::fs::write(dev.path().join(node), "").unwrap();
    }
    std::fs::create_dir(dev.path().join("dri")).unwrap();
    let found = devices(dev.path());
    let names: Vec<_> = found
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(names, ["dri", "hidraw3", "nvidia0", "nvidiactl"]);

    // Excluding an owned Valve Steam Controller hidraw node keeps all other hidraw nodes intact.
    std::fs::write(dev.path().join("hidraw4"), "").unwrap();
    let filtered = devices_excluding(dev.path(), &[PathBuf::from("/dev/hidraw3")]);
    let filtered_names: Vec<_> = filtered
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(filtered_names, ["dri", "hidraw4", "nvidia0", "nvidiactl"]);
}

#[test]
fn real_paths_are_added() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let paths = with_real_paths([link.clone(), PathBuf::new(), "relative".into()]);
    assert!(paths.contains(&link));
    assert!(paths.contains(&std::fs::canonicalize(&real).unwrap()));
    assert_eq!(paths.len(), 2);
}

#[test]
fn nixos_fhs_host_etc_and_current_system_are_bound_read_only() {
    let mut h = host();
    h.root.insert(0, RootEntry::Dir(".host-etc".into()));
    h.root.push(RootEntry::Dir("nix".into()));

    for no_home in [true, false] {
        let a = args(&h, &plan(true, no_home, SandboxKind::PressureVessel));
        assert!(
            has(&a, &["--ro-bind", "/.host-etc", "/.host-etc"]),
            "no_home={no_home}: {a:?}"
        );
        assert!(
            !has(&a, &["--bind", "/.host-etc", "/.host-etc"]),
            "no_home={no_home}: {a:?}"
        );
        assert!(
            has(&a, &["--ro-bind", "/nix", "/nix"]),
            "no_home={no_home}: {a:?}"
        );
        assert!(
            pos(&a, &["--tmpfs", "/run"])
                < pos(
                    &a,
                    &[
                        "--ro-bind-try",
                        "/run/current-system",
                        "/run/current-system"
                    ]
                ),
            "no_home={no_home}: {a:?}"
        );
    }
}

#[test]
fn system_paths_cover_nix_and_host_etc() {
    for p in [
        "/usr/bin/umu-run",
        "/opt/tools",
        "/etc/zoneinfo",
        "/nix/store/abc-proton",
        "/.host-etc/resolv.conf",
    ] {
        assert!(is_system_path(Path::new(p)), "{p}");
    }
    for p in [
        "/usr2/bin",
        "/home/u/proton",
        "/run/systemd/resolve/stub-resolv.conf",
        "etc/resolv.conf",
    ] {
        assert!(!is_system_path(Path::new(p)), "{p}");
    }
}

#[test]
fn symlinked_tool_paths_skip_bound_symlink_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let home_dir = dir.path().join("home");
    let compat = home_dir.join("compat");
    let real_proton = dir.path().join("real-proton");
    let mangohud_dir = home_dir.join("mangohud");
    let real_conf_dir = dir.path().join("store-conf");
    std::fs::create_dir_all(&compat).unwrap();
    std::fs::create_dir_all(&real_proton).unwrap();
    std::fs::create_dir_all(&mangohud_dir).unwrap();
    std::fs::create_dir_all(&real_conf_dir).unwrap();

    let proton_link = compat.join("proton-wineland");
    std::os::unix::fs::symlink(&real_proton, &proton_link).unwrap();
    let real_conf = real_conf_dir.join("MangoHud.conf");
    std::fs::write(&real_conf, "fps\n").unwrap();
    let conf_link = mangohud_dir.join("MangoHud.conf");
    std::os::unix::fs::symlink(&real_conf, &conf_link).unwrap();

    let canonical_proton = std::fs::canonicalize(&real_proton).unwrap();
    let canonical_conf = std::fs::canonicalize(&real_conf).unwrap();
    let h = HostLayout {
        home: home_dir.clone(),
        ..host()
    };

    // With no_home=false, $HOME is already bound from the host, so the
    // symlink inside $HOME must not be mounted over itself.
    let mut p_keep_home = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: false,
        },
        kind: SandboxKind::Proton,
        game_dirs: Vec::new(),
        tool_dirs: vec![proton_link.clone()],
        overlay_dirs: Vec::new(),
        home: dir.path().join("sandbox-home"),
        gamescope: false,
    };
    prepare_plan(&h, &mut p_keep_home);
    assert!(!p_keep_home.tool_dirs.contains(&proton_link));
    assert!(p_keep_home.tool_dirs.contains(&canonical_proton));

    // With no_home=true, $HOME is replaced by the empty sandbox home, so
    // the standalone proton symlink can be mounted at its path, while a
    // symlink child inside an already-bound parent dir is skipped.
    let mut p_no_home = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: true,
        },
        kind: SandboxKind::Proton,
        game_dirs: Vec::new(),
        tool_dirs: vec![proton_link.clone(), mangohud_dir.clone(), conf_link.clone()],
        overlay_dirs: Vec::new(),
        home: dir.path().join("sandbox-home"),
        gamescope: false,
    };
    prepare_plan(&h, &mut p_no_home);
    assert!(p_no_home.tool_dirs.contains(&proton_link));
    assert!(p_no_home.tool_dirs.contains(&canonical_proton));
    assert!(!p_no_home.tool_dirs.contains(&conf_link));
    assert!(p_no_home.tool_dirs.contains(&canonical_conf));
}

/// Runs `argv` and returns its status and output.
async fn run(argv: Vec<String>, env: &[(&str, &str)]) -> (bool, String) {
    let mut argv = argv.into_iter();
    let spec = CommandSpec::new(argv.next().unwrap())
        .args(argv)
        .envs(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let r = irori_core_io::process::run(&spec, Default::default())
        .await
        .unwrap();
    (r.success(), format!("{}{}", r.stdout, r.stderr))
}

fn smoke() -> bool {
    std::env::var_os("IRORI_SANDBOX_SMOKE").is_some()
}

#[tokio::test]
#[ignore = "starts a real sandbox: IRORI_SANDBOX_SMOKE=1"]
async fn a_native_program_runs_sandboxed() {
    assert!(smoke());
    let game = tempfile::tempdir().unwrap();
    let own = tempfile::tempdir().unwrap();
    let plan = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: true,
        },
        kind: SandboxKind::Native,
        game_dirs: vec![game.path().to_path_buf()],
        tool_dirs: Vec::new(),
        overlay_dirs: Vec::new(),
        home: own.path().join("home"),
        gamescope: false,
    };
    let id = GameId::new(irori_core::Runner::Sideload, "smoke");
    let mut argv = wrapper(&id, plan).await.unwrap();
    let script = r#"
        echo saved > "$GAME/save.txt" || exit 2
        echo mine > "$HOME/own.txt" || exit 3
        test -e "$REPO/Cargo.toml" && exit 4
        test "$(grep -c : /proc/net/dev)" = 1 || exit 5
        test "$IRORI_SANDBOX" = 1 || exit 6
        env | grep -q '^CARGO_' && exit 7
        grep -qa CARGO_ /proc/1/environ && exit 8
        test -n "$PATH" || exit 9
        echo ok"#;
    argv.extend(["/bin/sh".into(), "-c".into(), script.into()]);
    let game_dir = game.path().to_string_lossy().into_owned();
    let (ok, out) = run(
        argv,
        &[("GAME", &game_dir), ("REPO", env!("CARGO_MANIFEST_DIR"))],
    )
    .await;
    assert!(ok, "{out}");
    assert_eq!(out.trim(), "ok");
    assert!(game.path().join("save.txt").is_file());
    assert!(own.path().join("home/own.txt").is_file());
}

#[tokio::test]
#[ignore = "starts Wine in a real sandbox: IRORI_SANDBOX_SMOKE=1"]
async fn a_wine_program_runs_sandboxed() {
    assert!(smoke());
    let Ok(wine) = which::which("wine") else {
        return;
    };
    let pfx = tempfile::tempdir().unwrap();
    let own = tempfile::tempdir().unwrap();
    let plan = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: true,
        },
        kind: SandboxKind::Wine {
            wineserver: which::which("wineserver").ok(),
        },
        game_dirs: vec![pfx.path().to_path_buf()],
        tool_dirs: Vec::new(),
        overlay_dirs: Vec::new(),
        home: own.path().join("home"),
        gamescope: false,
    };
    let id = GameId::new(irori_core::Runner::Sideload, "smoke-wine");
    let mut argv = wrapper(&id, plan).await.unwrap();
    argv.extend([
        wine.to_string_lossy().into_owned(),
        "cmd".into(),
        "/c".into(),
        "echo hello from wine".into(),
    ]);
    let prefix = pfx.path().to_string_lossy().into_owned();
    let (ok, out) = run(argv, &[("WINEPREFIX", &prefix), ("WINEDEBUG", "-all")]).await;
    assert!(ok, "{out}");
    assert!(out.contains("hello from wine"), "{out}");
    assert!(pfx.path().join("system.reg").is_file());
}

#[tokio::test]
#[ignore = "starts umu in a real sandbox: IRORI_SANDBOX_SMOKE=1 IRORI_SANDBOX_PROTON=<Proton folder>"]
async fn umu_runs_sandboxed() {
    assert!(smoke());
    let (Some(proton), Ok(umu)) = (
        std::env::var_os("IRORI_SANDBOX_PROTON").map(PathBuf::from),
        which::which("umu-run"),
    ) else {
        return;
    };
    let pfx = tempfile::tempdir().unwrap();
    let own = tempfile::tempdir().unwrap();
    let plan = SandboxPlan {
        settings: SandboxSettings {
            no_network: true,
            no_home: true,
        },
        kind: SandboxKind::PressureVessel,
        game_dirs: vec![pfx.path().to_path_buf()],
        tool_dirs: vec![proton.clone()],
        overlay_dirs: dirs::data_dir()
            .map(|d| d.join("umu"))
            .into_iter()
            .collect(),
        home: own.path().join("home"),
        gamescope: false,
    };
    let id = GameId::new(irori_core::Runner::Sideload, "smoke-umu");
    let mut argv = wrapper(&id, plan).await.unwrap();
    argv.extend([
        umu.to_string_lossy().into_owned(),
        "cmd".into(),
        "/c".into(),
        "echo hello from umu".into(),
    ]);
    let prefix = pfx.path().to_string_lossy().into_owned();
    let proton = proton.to_string_lossy().into_owned();
    let (ok, out) = run(
        argv,
        &[
            ("WINEPREFIX", &prefix),
            ("PROTONPATH", &proton),
            ("GAMEID", "umu-0"),
        ],
    )
    .await;
    assert!(ok, "{out}");
    assert!(out.contains("hello from umu"), "{out}");
}

#[tokio::test]
async fn bwrap_check_caches_positive_results_only_and_invalidates_if_binary_removed() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let fake_bwrap = tmp.path().join("bwrap");
    std::fs::write(&fake_bwrap, b"").unwrap();
    let cache: parking_lot::Mutex<Option<VerifiedBwrap>> = parking_lot::Mutex::new(None);
    let probes = AtomicUsize::new(0);

    // Failure is never cached.
    let err = check_with_cache(&cache, || async {
        probes.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::anyhow!("bwrap unavailable"))
    })
    .await;
    assert!(err.is_err());
    assert_eq!(probes.load(Ordering::SeqCst), 1);
    assert!(cache.lock().is_none());

    // Success is cached and reused without re-probing while binary exists.
    let b1 = fake_bwrap.clone();
    let first = check_with_cache(&cache, || async {
        probes.fetch_add(1, Ordering::SeqCst);
        Ok((b1, Some((0, 11))))
    })
    .await
    .unwrap();
    assert_eq!(first, (fake_bwrap.clone(), Some((0, 11))));
    assert_eq!(probes.load(Ordering::SeqCst), 2);

    let second = check_with_cache(&cache, || async {
        probes.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::anyhow!("should not run on cache hit"))
    })
    .await
    .unwrap();
    assert_eq!(second, first);
    assert_eq!(probes.load(Ordering::SeqCst), 2);

    // Removing the binary invalidates the cache so the next check re-probes.
    std::fs::remove_file(&fake_bwrap).unwrap();
    let after_remove = check_with_cache(&cache, || async {
        probes.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::anyhow!("missing after removal"))
    })
    .await;
    assert!(after_remove.is_err());
    assert_eq!(probes.load(Ordering::SeqCst), 3);
    assert!(cache.lock().is_none());
}
