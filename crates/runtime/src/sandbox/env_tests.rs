use super::*;

#[test]
fn only_the_games_variables_pass_into_the_sandbox() {
    let vars = [
        ("LANG", "de_DE.UTF-8"),
        ("LC_TIME", "de_DE.UTF-8"),
        ("DISPLAY", ":0"),
        ("XAUTHORITY", "/run/user/1000/xauth"),
        ("DXVK_HUD", "fps"),
        ("WINEDEBUG", "-all"),
        ("GITHUB_TOKEN", "ghp_x"),
        ("AWS_SECRET_ACCESS_KEY", "x"),
        ("STEAM_API_KEY", "x"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
        ("SSH_AUTH_SOCK", "/run/user/1000/ssh"),
        ("EDITOR", "vim"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let kept: Vec<String> = host_env(vars).into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        kept,
        [
            "DISPLAY",
            "DXVK_HUD",
            "LANG",
            "LC_TIME",
            "WINEDEBUG",
            "XAUTHORITY"
        ]
    );
}

#[test]
fn finds_the_x_displays_socket() {
    let x = |n: &str| Some(PathBuf::from(format!("/tmp/.X11-unix/X{n}")));
    assert_eq!(x11_socket(":0"), x("0"));
    assert_eq!(x11_socket(":1.0"), x("1"));
    assert_eq!(x11_socket("unix:12"), x("12"));
    assert_eq!(x11_socket("otherhost:0"), None);
    assert_eq!(x11_socket(":"), None);
    assert_eq!(x11_socket(""), None);
    assert_eq!(x11_socket(":0/../../etc"), None);
}

#[test]
fn host_env_reinjects_saved_mangohud_and_respects_explicit_value() {
    let vars =
        [("DISPLAY", ":0"), ("LANG", "en_US.UTF-8")].map(|(k, v)| (k.to_string(), v.to_string()));
    let kept = host_env_with_saved_mangohud(vars.clone(), Some(std::ffi::OsStr::new("1")));
    assert!(kept.contains(&("MANGOHUD".to_string(), "1".to_string())));

    // If the environment already carries MANGOHUD, do not duplicate or overwrite it.
    let with_existing =
        [("DISPLAY", ":0"), ("MANGOHUD", "0")].map(|(k, v)| (k.to_string(), v.to_string()));
    let kept_existing =
        host_env_with_saved_mangohud(with_existing, Some(std::ffi::OsStr::new("1")));
    assert_eq!(
        kept_existing
            .iter()
            .filter(|(k, _)| k == "MANGOHUD")
            .collect::<Vec<_>>(),
        vec![&("MANGOHUD".to_string(), "0".to_string())]
    );

    // No duplicate entries in HOST_ENV_PREFIXES.
    let mut prefixes: Vec<&str> = HOST_ENV_PREFIXES.to_vec();
    prefixes.sort_unstable();
    let before = prefixes.len();
    prefixes.dedup();
    assert_eq!(before, prefixes.len());
}

#[test]
fn bwrap_launch_env_overrides_saved_host_mangohud() {
    let host = HostLayout {
        root: Vec::new(),
        home: PathBuf::from("/home/u"),
        runtime_dir: None,
        sockets: Vec::new(),
        x11_socket: None,
        env: host_env_with_saved_mangohud(
            [("DISPLAY".to_string(), ":0".to_string())],
            Some(std::ffi::OsStr::new("1")),
        ),
        env_program: None,
        xauthority: None,
        devices: Vec::new(),
        resolver_dirs: Vec::new(),
        overlay: false,
        disable_userns: false,
    };
    let plan = SandboxPlan {
        settings: irori_settings_schema::SandboxSettings::default(),
        kind: SandboxKind::Native,
        home: PathBuf::from("/home/u/.sandbox"),
        game_dirs: Vec::new(),
        tool_dirs: Vec::new(),
        overlay_dirs: Vec::new(),
        gamescope: false,
    };
    let wrapper = bwrap_args("/usr/bin/bwrap", &host, &plan);
    let spec_override = CommandSpec::new("/game")
        .env("MANGOHUD", "0")
        .wrapped(std::slice::from_ref(&wrapper));
    let expanded = spec_override.expanded_args();
    let host_pos = expanded
        .windows(3)
        .position(|w| w == ["--setenv", "MANGOHUD", "1"])
        .expect("host MANGOHUD forwarded");
    let override_pos = expanded
        .windows(3)
        .position(|w| w == ["--setenv", "MANGOHUD", "0"])
        .expect("spec MANGOHUD override expanded");
    assert!(override_pos > host_pos);

    let spec_remove = CommandSpec::new("/game")
        .env_remove("MANGOHUD")
        .wrapped(&[wrapper]);
    let expanded_remove = spec_remove.expanded_args();
    let host_pos = expanded_remove
        .windows(3)
        .position(|w| w == ["--setenv", "MANGOHUD", "1"])
        .expect("host MANGOHUD forwarded");
    let unset_pos = expanded_remove
        .windows(2)
        .position(|w| w == ["--unsetenv", "MANGOHUD"])
        .expect("spec MANGOHUD unset expanded");
    assert!(unset_pos > host_pos);
}

#[test]
fn applies_to_managed_non_emulation_stores_on_linux_and_windows() {
    use irori_core::{HostPlatform, Runner};

    let managed = [
        Runner::Legendary,
        Runner::Gog,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
        Runner::GameJolt,
        Runner::Xbox,
        Runner::BattleNet,
        Runner::Sideload,
        Runner::Recomp,
    ];
    let excluded = [Runner::Steam, Runner::Launchers, Runner::Emulation];

    for host in [HostPlatform::Linux, HostPlatform::Windows] {
        for r in &managed {
            assert!(applies_to_on(host, r), "{r:?} should apply on {host:?}");
        }
        for r in &excluded {
            assert!(
                !applies_to_on(host, r),
                "{r:?} should be excluded on {host:?}"
            );
        }
    }
    for r in managed.into_iter().chain(excluded) {
        assert!(
            !applies_to_on(HostPlatform::Mac, &r),
            "{r:?} should be excluded on macOS"
        );
    }
}

#[test]
fn preview_wrapper_matches_host_platform() {
    use irori_core::HostPlatform;
    assert_eq!(
        preview_wrapper_on(HostPlatform::Linux),
        vec!["bwrap".to_string(), "…".to_string()]
    );
    assert_eq!(
        preview_wrapper_on(HostPlatform::Windows),
        vec!["irori-sandbox".to_string(), "…".to_string()]
    );
    assert!(preview_wrapper_on(HostPlatform::Mac).is_empty());
}
