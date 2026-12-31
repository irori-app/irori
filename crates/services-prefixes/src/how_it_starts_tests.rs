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
    let native = assemble_flatpak_preview(
        LaunchPreview::default(),
        "org.prismlauncher.PrismLauncher",
        "/tmp/prism-cwd",
        vec!["--launch".into(), "Survival".into()],
        false,
        true,
    );
    assert_eq!(
        native.command,
        vec![
            "flatpak",
            "run",
            "--cwd=/tmp/prism-cwd",
            "org.prismlauncher.PrismLauncher",
            "--launch",
            "Survival",
        ]
    );

    let host = assemble_flatpak_preview(
        LaunchPreview::default(),
        "org.flatpak.Builder",
        "/tmp/builder-cwd",
        vec!["--version".into()],
        true,
        true,
    );
    assert_eq!(
        host.command,
        vec![
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--directory=/tmp/builder-cwd",
            "flatpak",
            "run",
            "--cwd=/tmp/builder-cwd",
            "org.flatpak.Builder",
            "--version",
        ]
    );
}

#[test]
fn flatpak_preview_avoids_double_flatpak_spawn_with_host_gamescope_and_wraps_gamemode_inside_host()
{
    let host_gamescope_preview = LaunchPreview {
        wrappers: vec![
            vec![
                "flatpak-spawn".into(),
                "--host".into(),
                "--watch-bus".into(),
                "--env=FOO=1".into(),
                "/usr/bin/gamescope".into(),
                "-f".into(),
                "--".into(),
            ],
            vec!["/usr/bin/mangohud".into()],
            vec!["gamemoderun".into()],
        ],
        sandboxed: true,
        ..Default::default()
    };
    let how = assemble_flatpak_preview(
        host_gamescope_preview.clone(),
        "com.hypixel.HytaleLauncher",
        "/tmp/hytale",
        vec!["--fullscreen".into()],
        true,
        true,
    );
    assert!(!how.sandboxed);
    assert_eq!(
        how.command,
        vec![
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--env=FOO=1",
            "--directory=/tmp/hytale",
            "/usr/bin/gamescope",
            "-f",
            "--",
            "gamemoderun",
            "flatpak",
            "run",
            "--cwd=/tmp/hytale",
            "com.hypixel.HytaleLauncher",
            "--fullscreen",
        ]
    );

    let watched = assemble_flatpak_preview(
        host_gamescope_preview,
        "com.hypixel.HytaleLauncher",
        "/tmp/hytale",
        vec![],
        true,
        false,
    );
    assert_eq!(
        watched.command,
        vec![
            "flatpak-spawn",
            "--host",
            "--env=FOO=1",
            "--directory=/tmp/hytale",
            "/usr/bin/gamescope",
            "-f",
            "--",
            "gamemoderun",
            "flatpak",
            "run",
            "--cwd=/tmp/hytale",
            "com.hypixel.HytaleLauncher",
        ]
    );

    let gamemode_only = assemble_flatpak_preview(
        LaunchPreview {
            wrappers: vec![vec!["gamemoderun".into()]],
            ..Default::default()
        },
        "org.flatpak.Builder",
        "/tmp/builder",
        vec!["--version".into()],
        true,
        true,
    );
    assert_eq!(
        gamemode_only.command,
        vec![
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--directory=/tmp/builder",
            "gamemoderun",
            "flatpak",
            "run",
            "--cwd=/tmp/builder",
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
