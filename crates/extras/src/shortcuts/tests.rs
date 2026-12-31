use super::*;
use irori_core::Runner;

#[test]
fn launcher_shortcuts_open_the_launcher() {
    let l = LauncherCommand {
        program: "/usr/bin/irori".into(),
        prefix_args: vec![],
        working_dir: "/".into(),
    };
    let client = launcher_client(
        "battlenet",
        "Battle.net",
        Some(Path::new("/p/drive_c/Battle.net/Battle.net Launcher.exe")),
    );
    assert_eq!(client_of(&client.id()), Some("battlenet"));
    assert_eq!(
        l.launch_args(&client.id()),
        ["/usr/bin/irori", "--open-launcher", "battlenet"]
    );
    assert_eq!(
        icon::windows_program(&client).as_deref(),
        Some(Path::new("/p/drive_c/Battle.net/Battle.net Launcher.exe"))
    );
    // A launcher's game is a game.
    assert_eq!(
        client_of(&GameId::new(Runner::Launchers, "battlenet:wow")),
        None
    );
    assert_eq!(client_of(&GameId::new(Runner::Gog, "client:x")), None);
}

#[test]
fn launch_args() {
    let l = LauncherCommand {
        program: "flatpak".into(),
        prefix_args: vec!["run".into(), "x.Irori".into()],
        working_dir: "/".into(),
    };
    assert_eq!(
        l.launch_args(&GameId::new(Runner::Zoom, "42")),
        [
            "flatpak",
            "run",
            "x.Irori",
            "--launch",
            "zoom/42",
            "--minimized"
        ]
    );
}

#[test]
fn windows_shortcut_args_formats_silent_game_and_launcher_entries() {
    let l = LauncherCommand {
        program: r"C:\Program Files\Irori\irori.exe".into(),
        prefix_args: vec![],
        working_dir: r"C:\Program Files\Irori".into(),
    };
    assert_eq!(
        l.windows_shortcut_args(&GameId::new(Runner::Sideload, "my \"game\"")),
        r#""--launch" "sideload/my \"game\"" "--minimized""#
    );
    let client = launcher_client("battlenet", "Battle.net", None);
    assert_eq!(
        l.windows_shortcut_args(&client.id()),
        r#""--open-launcher" "battlenet""#
    );
}

#[test]
fn macos_launch_script_formats_silent_game_and_launcher_entries() {
    let l = LauncherCommand {
        program: "/Applications/Irori's App/irori".into(),
        prefix_args: vec![],
        working_dir: "/Applications".into(),
    };
    assert_eq!(
        l.macos_launch_script(&GameId::new(Runner::Gog, "quote' space")),
        "#!/bin/sh\nexec '/Applications/Irori'\\''s App/irori' '--launch' 'gog/quote'\\'' space' '--minimized'\n"
    );
    let client = launcher_client("ea", "EA app", None);
    assert_eq!(
        l.macos_launch_script(&client.id()),
        "#!/bin/sh\nexec '/Applications/Irori'\\''s App/irori' '--open-launcher' 'ea'\n"
    );
}

#[test]
fn nixos_launcher_command_never_uses_nix_store_path() {
    let resolved = irori_core_io::host::resolve_external_command(
        None,
        None,
        None,
        Some(Path::new(
            "/nix/store/abcdef-irori-unwrapped-1.5.0/bin/.irori-wrapped",
        )),
        None,
        Some(Path::new("/home/u")),
        true,
    )
    .unwrap();
    let launcher = LauncherCommand::from(resolved);
    assert_eq!(launcher.program, "irori");
    assert!(launcher.prefix_args.is_empty());
    assert_eq!(launcher.working_dir, PathBuf::from("/home/u"));
    assert_eq!(
        launcher.launch_args(&GameId::new(Runner::Gog, "42")),
        ["irori", "--launch", "gog/42", "--minimized"]
    );
}
