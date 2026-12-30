use super::*;

#[test]
fn secrets_are_masked_and_the_command_reads_in_order() {
    let preview = LaunchPreview {
        env: vec![
            ("EPIC_TOKEN".into(), "abc".into()),
            ("STORE".into(), "egl".into()),
            ("API_KEY".into(), String::new()),
        ],
        wrappers: vec![vec!["gamemoderun".into()], vec!["env".into(), "-u".into()]],
        runner: vec!["/p/proton".into(), "waitforexitandrun".into()],
        prefix: Some(PathBuf::from("/pfx")),
        sandboxed: false,
        without_wine: false,
    };
    let how = assemble(
        preview,
        Some(PathBuf::from("/games/x/Game.exe")),
        Some("/games/x"),
        vec!["-windowed".into()],
    );
    assert_eq!(
        how.command,
        [
            "gamemoderun",
            "env",
            "-u",
            "/p/proton",
            "waitforexitandrun",
            "/games/x/Game.exe",
            "-windowed"
        ]
    );
    assert_eq!(how.env[0], ("EPIC_TOKEN".to_string(), MASK.to_string()));
    assert_eq!(how.env[1].1, "egl");
    assert_eq!(how.masked, 1);
    let line = how.as_command();
    assert!(!line.contains("abc"));
    assert!(line.starts_with("EPIC_TOKEN="));
    assert!(line.ends_with("/games/x/Game.exe -windowed"));
}

#[test]
fn without_a_known_program_the_command_names_the_folder() {
    let how = assemble(LaunchPreview::default(), None, Some("/games/x"), Vec::new());
    assert!(how.program_from_store);
    assert_eq!(how.command, ["/games/x"]);
}

#[test]
fn flatpak_preview_command_places_cwd_before_app_id_and_args_after() {
    let (prog, args) = flatpak_preview_command(
        "org.prismlauncher.PrismLauncher",
        "/tmp/prism-cwd",
        vec!["--launch".into(), "Survival".into()],
        false,
    );
    assert_eq!(prog, PathBuf::from("flatpak"));
    assert_eq!(
        args,
        vec![
            "run",
            "--cwd=/tmp/prism-cwd",
            "org.prismlauncher.PrismLauncher",
            "--launch",
            "Survival",
        ]
    );

    let (host_prog, host_args) = flatpak_preview_command(
        "org.flatpak.Builder",
        "/tmp/builder-cwd",
        vec!["--version".into()],
        true,
    );
    assert_eq!(host_prog, PathBuf::from("flatpak-spawn"));
    assert_eq!(
        host_args,
        vec![
            "--host",
            "flatpak",
            "run",
            "--cwd=/tmp/builder-cwd",
            "org.flatpak.Builder",
            "--version",
        ]
    );
}

#[test]
fn ms_store_preview_formats_shell_apps_folder_uri() {
    let how = ms_store_preview("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App");
    assert!(how.without_wine);
    assert!(how.handed_over);
    assert_eq!(
        how.command,
        vec![
            "rundll32.exe",
            "shell32.dll,ShellExec_RunDLL",
            r"shell:AppsFolder\Microsoft.MinecraftUWP_8wekyb3d8bbwe!App",
        ]
    );
}
