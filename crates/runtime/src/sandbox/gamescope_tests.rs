#![allow(clippy::unwrap_used, reason = "unit test helper or assertion")]

use std::os::unix::fs::PermissionsExt as _;
use std::process::Command;

use super::*;

fn env_binary() -> PathBuf {
    ["/usr/bin/env", "/bin/env"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .or_else(|| which::which("env").ok())
        .unwrap()
}

fn host_layout() -> HostLayout {
    HostLayout {
        root: vec![
            RootEntry::Symlink("bin".into(), "usr/bin".into()),
            RootEntry::Dir("etc".into()),
            RootEntry::Dir("home".into()),
            RootEntry::Dir("usr".into()),
            RootEntry::Dir("var".into()),
        ],
        home: "/home/u".into(),
        runtime_dir: Some("/run/user/1000".into()),
        sockets: vec![
            "/run/user/1000/wayland-0".into(),
            "/run/user/1000/pipewire-0".into(),
        ],
        x11_socket: Some("/tmp/.X11-unix/X0".into()),
        env: vec![
            ("DISPLAY".into(), ":0".into()),
            ("ENABLE_GAMESCOPE_WSI".into(), "0".into()),
            ("LANG".into(), "en_US.UTF-8".into()),
            ("LANGUAGE".into(), "".into()),
            ("MANGOHUD".into(), "1".into()),
            ("WAYLAND_DISPLAY".into(), "wayland-0".into()),
            ("XAUTHORITY".into(), "/run/user/1000/xauth_host".into()),
            ("XDG_CURRENT_DESKTOP".into(), "KDE".into()),
            ("XDG_RUNTIME_DIR".into(), "/run/user/1000".into()),
            ("XDG_SESSION_TYPE".into(), "wayland".into()),
        ],
        env_program: Some(env_binary()),
        xauthority: Some("/run/user/1000/xauth_host".into()),
        devices: vec!["/dev/dri".into()],
        resolver_dirs: vec!["/run/systemd/resolve".into()],
        overlay: true,
        disable_userns: true,
    }
}

fn gs_plan(no_network: bool, no_home: bool, kind: SandboxKind) -> SandboxPlan {
    SandboxPlan {
        settings: SandboxSettings {
            no_network,
            no_home,
        },
        kind,
        game_dirs: vec!["/games/Cyberpunk".into(), "/home/u/Prefixes/cp".into()],
        tool_dirs: vec!["/home/u/.local/share/irori/tools/proton/CachyOS".into()],
        overlay_dirs: Vec::new(),
        home: "/home/u/.local/share/irori/sandbox/gog/cp".into(),
        gamescope: true,
    }
}

fn has(args: &[String], seq: &[&str]) -> bool {
    args.windows(seq.len())
        .any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

fn pos(args: &[String], seq: &[&str]) -> usize {
    args.windows(seq.len())
        .position(|w| w.iter().zip(seq).all(|(a, b)| a == b))
        .unwrap_or_else(|| panic!("{seq:?} not in {args:?}"))
}

fn count_seq(args: &[String], seq: &[&str]) -> usize {
    args.windows(seq.len())
        .filter(|w| w.iter().zip(seq).all(|(a, b)| a == b))
        .count()
}

/// Execute the generated Gamescope sandbox trampoline against a fake `bwrap`
/// script inside a temp dir, returning `(bwrap_process_env, bwrap_argv)`.
fn run_trampoline(
    host: &HostLayout,
    plan: &SandboxPlan,
    game_spec: CommandSpec,
    outer_env: &[(&str, &str)],
) -> (Vec<String>, Vec<String>) {
    let td = tempfile::tempdir().unwrap();
    let env_out = td.path().join("env.out");
    let argv_out = td.path().join("argv.out");
    let fake_bwrap = td.path().join("fake-bwrap");
    let env_bin = env_binary();
    let script = format!(
        "#!/bin/sh\n'{}' > '{}'\nfor a in \"$@\"; do printf '%s\\0' \"$a\"; done > '{}'\n",
        env_bin.display(),
        env_out.display(),
        argv_out.display()
    );
    std::fs::write(&fake_bwrap, script).unwrap();
    std::fs::set_permissions(&fake_bwrap, std::fs::Permissions::from_mode(0o755)).unwrap();

    let wrapper = bwrap_args(&fake_bwrap.to_string_lossy(), host, plan);
    let wrapped = game_spec.wrapped(&[wrapper]);
    let mut cmd = Command::new(&wrapped.program);
    cmd.args(wrapped.expanded_args());
    cmd.env_clear();
    for (k, v) in outer_env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "trampoline failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let env_lines: Vec<String> = std::fs::read_to_string(&env_out)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let raw_argv = std::fs::read(&argv_out).unwrap();
    let mut argv: Vec<String> = raw_argv
        .split(|&b| b == 0)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    if argv.last().is_some_and(String::is_empty) {
        argv.pop();
    }
    (env_lines, argv)
}

#[test]
fn gamescope_sandbox_forwards_nested_display_and_hides_host_sockets() {
    let spec = CommandSpec::new("/path/to/umu-run")
        .args(["/games/Cyberpunk/bin/Cyberpunk 2077.exe", "--launcher-skip"])
        .env("WINEPREFIX", "/home/u/Prefixes/cp")
        .env("MANGOHUD_CONFIGFILE", "/state/mangohud/gog-cp.conf")
        .env_remove("MANGOHUD");
    let (proc_env, argv) = run_trampoline(
        &host_layout(),
        &gs_plan(false, true, SandboxKind::PressureVessel),
        spec,
        &[
            ("DISPLAY", ":2"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-1"),
            ("XDG_SESSION_TYPE", "x11"),
            ("XDG_CURRENT_DESKTOP", "gamescope"),
            ("STEAM_GAME_DISPLAY_0", ":2"),
            ("ENABLE_GAMESCOPE_WSI", "1"),
            ("SECRET_TOKEN", "top-secret"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
        ],
    );

    // `env -i` cleared bwrap's own process environment before exec.
    assert!(
        !proc_env.iter().any(|l| l.starts_with("SECRET_TOKEN=")
            || l.starts_with("DBUS_SESSION_BUS_ADDRESS=")
            || l.starts_with("DISPLAY=")),
        "bwrap process env leaked: {proc_env:?}"
    );
    assert!(!argv.iter().any(|x| x.contains("SECRET_TOKEN")));

    // Foundation ordering: --clearenv, --tmpfs /tmp, --tmpfs /run, --dir $r.
    let clear = pos(&argv, &["--clearenv"]);
    let tmpfs_tmp = pos(&argv, &["--tmpfs", "/tmp"]);
    let tmpfs_run = pos(&argv, &["--tmpfs", "/run"]);
    let rt_dir = pos(&argv, &["--perms", "0700", "--dir", "/run/user/1000"]);
    let x11_bind = pos(
        &argv,
        &["--ro-bind-try", "/tmp/.X11-unix/X2", "/tmp/.X11-unix/X2"],
    );
    let gs_wl_bind = pos(
        &argv,
        &[
            "--ro-bind-try",
            "/run/user/1000/gamescope-1",
            "/run/user/1000/gamescope-1",
        ],
    );
    let pw_bind = pos(
        &argv,
        &[
            "--ro-bind-try",
            "/run/user/1000/pipewire-0",
            "/run/user/1000/pipewire-0",
        ],
    );
    assert!(tmpfs_tmp < x11_bind);
    assert!(tmpfs_run < rt_dir && rt_dir < gs_wl_bind && rt_dir < pw_bind);
    assert_eq!(
        count_seq(
            &argv,
            &["--ro-bind-try", "/tmp/.X11-unix/X2", "/tmp/.X11-unix/X2"]
        ),
        1,
        "duplicate X11 socket bind when DISPLAY == STEAM_GAME_DISPLAY_0"
    );

    // Gamescope runtime vars forwarded after --clearenv.
    for pair in [
        ["--setenv", "DISPLAY", ":2"],
        ["--setenv", "GAMESCOPE_WAYLAND_DISPLAY", "gamescope-1"],
        ["--setenv", "XDG_SESSION_TYPE", "x11"],
        ["--setenv", "XDG_CURRENT_DESKTOP", "gamescope"],
        ["--setenv", "STEAM_GAME_DISPLAY_0", ":2"],
        ["--setenv", "ENABLE_GAMESCOPE_WSI", "1"],
    ] {
        assert!(clear < pos(&argv, &pair), "missing or misplaced {pair:?}");
    }

    // Host display sockets, host display vars, and host XAUTHORITY stay out.
    assert!(!has(&argv, &["--setenv", "WAYLAND_DISPLAY"]));
    assert!(!has(&argv, &["--setenv", "XAUTHORITY"]));
    assert!(!has(&argv, &["--setenv", "DISPLAY", ":0"]));
    assert!(!argv.iter().any(|x| x.contains("/tmp/.X11-unix/X0")));
    assert!(!argv.iter().any(|x| x.contains("/run/user/1000/wayland-0")));
    assert!(!argv.iter().any(|x| x.contains("/run/user/1000/xauth_host")));

    // Launch env, empty LANGUAGE, IRORI_SANDBOX, and game args with spaces stay intact.
    assert!(clear < pos(&argv, &["--unsetenv", "MANGOHUD"]));
    assert!(clear < pos(&argv, &["--setenv", "WINEPREFIX", "/home/u/Prefixes/cp"]));
    assert!(clear < pos(&argv, &["--setenv", "LANGUAGE", ""]));
    assert!(clear < pos(&argv, &["--setenv", "IRORI_SANDBOX", "1"]));
    let dashes = pos(&argv, &["--"]);
    assert_eq!(
        &argv[dashes + 1..],
        [
            "/path/to/umu-run",
            "/games/Cyberpunk/bin/Cyberpunk 2077.exe",
            "--launcher-skip"
        ]
    );
}

#[test]
fn gamescope_expose_wayland_forwards_wayland_display_once() {
    let (_, argv) = run_trampoline(
        &host_layout(),
        &gs_plan(false, true, SandboxKind::Native),
        CommandSpec::new("/bin/true"),
        &[
            ("DISPLAY", ":3"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-2"),
            ("WAYLAND_DISPLAY", "gamescope-2"),
            ("XDG_SESSION_TYPE", "wayland"),
            ("XDG_CURRENT_DESKTOP", "gamescope"),
        ],
    );
    assert!(has(&argv, &["--setenv", "WAYLAND_DISPLAY", "gamescope-2"]));
    assert!(has(&argv, &["--setenv", "XDG_SESSION_TYPE", "wayland"]));
    assert_eq!(
        count_seq(
            &argv,
            &[
                "--ro-bind-try",
                "/run/user/1000/gamescope-2",
                "/run/user/1000/gamescope-2"
            ]
        ),
        1
    );
}

#[test]
fn gamescope_trampoline_rejects_leaked_host_wayland_and_traversal() {
    let (_, leaked) = run_trampoline(
        &host_layout(),
        &gs_plan(true, true, SandboxKind::Native),
        CommandSpec::new("/bin/true"),
        &[
            ("DISPLAY", ":1"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"),
            ("WAYLAND_DISPLAY", "wayland-0"),
        ],
    );
    assert!(!has(&leaked, &["--setenv", "WAYLAND_DISPLAY"]));
    assert!(!leaked.iter().any(|x| x.contains("wayland-0")));
    assert!(has(
        &leaked,
        &[
            "--ro-bind-try",
            "/run/user/1000/gamescope-0",
            "/run/user/1000/gamescope-0"
        ]
    ));

    let (_, traversal) = run_trampoline(
        &host_layout(),
        &gs_plan(true, true, SandboxKind::Native),
        CommandSpec::new("/bin/true"),
        &[
            ("DISPLAY", ":0/../../etc"),
            ("STEAM_GAME_DISPLAY_0", "evilhost:1"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "../../etc/passwd"),
        ],
    );
    assert!(!traversal.iter().any(|x| x.starts_with("/tmp/.X11-unix/")));
    assert!(!traversal.iter().any(|x| x.contains("passwd")));
}

#[test]
fn gamescope_trampoline_creates_runtime_dir_without_wayland_and_supports_fallback() {
    // Pure X11 (both Wayland vars unset): --perms 0700 --dir $r must still run before audio sockets.
    let (_, x11_only) = run_trampoline(
        &host_layout(),
        &gs_plan(false, true, SandboxKind::Native),
        CommandSpec::new("/bin/true"),
        &[("DISPLAY", ":0")],
    );
    let tmpfs_run = pos(&x11_only, &["--tmpfs", "/run"]);
    let rt_dir = pos(&x11_only, &["--perms", "0700", "--dir", "/run/user/1000"]);
    let pw_bind = pos(
        &x11_only,
        &[
            "--ro-bind-try",
            "/run/user/1000/pipewire-0",
            "/run/user/1000/pipewire-0",
        ],
    );
    assert!(tmpfs_run < rt_dir && rt_dir < pw_bind);
    assert!(has(
        &x11_only,
        &["--ro-bind-try", "/tmp/.X11-unix/X0", "/tmp/.X11-unix/X0"]
    ));

    // scopebuddy no-gamescope fallback on Wayland (GAMESCOPE_WAYLAND_DISPLAY unset).
    let (_, fallback) = run_trampoline(
        &host_layout(),
        &gs_plan(false, true, SandboxKind::Native),
        CommandSpec::new("/bin/true"),
        &[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")],
    );
    assert!(has(&fallback, &["--setenv", "DISPLAY", ":0"]));
    assert!(has(
        &fallback,
        &["--setenv", "WAYLAND_DISPLAY", "wayland-0"]
    ));
    assert!(has(
        &fallback,
        &[
            "--ro-bind-try",
            "/run/user/1000/wayland-0",
            "/run/user/1000/wayland-0"
        ]
    ));
}

#[test]
fn gamescope_sandbox_preserves_wineserver_pressure_vessel_and_user_overrides() {
    // Plain Wine preserves WAIT_FOR_WINESERVER after `--`.
    let (_, wine_argv) = run_trampoline(
        &host_layout(),
        &gs_plan(
            true,
            true,
            SandboxKind::Wine {
                wineserver: Some("/usr/bin/wineserver".into()),
            },
        ),
        CommandSpec::new("/usr/bin/wine").arg("game.exe"),
        &[
            ("DISPLAY", ":1"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"),
        ],
    );
    let dashes = pos(&wine_argv, &["--"]);
    assert_eq!(
        &wine_argv[dashes + 1..],
        [
            "/bin/sh",
            "-c",
            WAIT_FOR_WINESERVER,
            "irori-sandbox",
            "/usr/bin/wineserver",
            "/usr/bin/wine",
            "game.exe",
        ]
    );
    assert!(has(&wine_argv, &["--unshare-net"]));
    assert!(has(
        &wine_argv,
        &["--ro-bind-try", "/tmp/.X11-unix/X1", "/tmp/.X11-unix/X1"]
    ));

    // PressureVessel keeps UMU_RUNTIME_UPDATE=0, overlay mounts, no --disable-userns,
    // and user ENABLE_GAMESCOPE_WSI=0 in LAUNCH_ENV wins after dynamic ENABLE_GAMESCOPE_WSI=1.
    let mut pv_plan = gs_plan(true, true, SandboxKind::PressureVessel);
    pv_plan.overlay_dirs = vec!["/home/u/.local/share/umu".into()];
    let (_, pv_argv) = run_trampoline(
        &host_layout(),
        &pv_plan,
        CommandSpec::new("/usr/bin/umu-run").env("ENABLE_GAMESCOPE_WSI", "0"),
        &[
            ("DISPLAY", ":4"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"),
            ("ENABLE_GAMESCOPE_WSI", "1"),
        ],
    );
    assert!(!pv_argv.iter().any(|x| x == "--disable-userns"));
    assert!(has(&pv_argv, &["--setenv", "UMU_RUNTIME_UPDATE", "0"]));
    assert!(has(
        &pv_argv,
        &[
            "--overlay-src",
            "/home/u/.local/share/umu",
            "--tmp-overlay",
            "/home/u/.local/share/umu"
        ]
    ));
    let dyn_wsi = pos(&pv_argv, &["--setenv", "ENABLE_GAMESCOPE_WSI", "1"]);
    let user_wsi = pos(&pv_argv, &["--setenv", "ENABLE_GAMESCOPE_WSI", "0"]);
    assert!(dyn_wsi < user_wsi);
}
