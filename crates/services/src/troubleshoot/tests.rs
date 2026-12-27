use super::*;

#[test]
fn reads_game_output_and_log_tail() {
    let log = [
        "Irori 0.1.0 - Game (sideload:game)",
        r#"Settings: {"battlEyeRuntime":true,"eacRuntime":true}"#,
        "",
        "Launch command: /games/start.sh",
        "",
        "Starting",
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("game.log");
    std::fs::write(&path, log.join("\n")).unwrap();
    assert_eq!(read_game_output(&path).1, ["", "Starting"]);
    let long = format!("{}\nlast line\n", "x".repeat(200));
    std::fs::write(&path, long).unwrap();
    assert_eq!(read_tail(&path, 20).unwrap(), "last line\n");
}

#[test]
fn reads_the_verbs_of_wine_and_proton_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path();
    std::fs::create_dir_all(prefix.join("pfx")).unwrap();
    std::fs::write(
        prefix.join("pfx/winetricks.log"),
        "vcrun2022\n-q\n\nd3dcompiler_47\n",
    )
    .unwrap();
    std::fs::write(prefix.join("winetricks.log"), "vcrun2022\ncorefonts\n").unwrap();
    assert_eq!(
        installed_verbs(prefix),
        ["vcrun2022", "d3dcompiler_47", "corefonts"]
    );
    assert!(installed_verbs(&prefix.join("none")).is_empty());
}

#[test]
fn wineservers_are_found_by_their_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let proc = dir.path().join("proc");
    let prefix = dir.path().join("prefixes/Game");
    std::fs::create_dir_all(prefix.join("pfx")).unwrap();
    let other = dir.path().join("prefixes/Other");
    std::fs::create_dir_all(&other).unwrap();
    let mk = |pid: u32, comm: &str, prefix: &std::path::Path| {
        let d = proc.join(pid.to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
        let env = format!(
            "HOME=/home/u\0WINEPREFIX={}/\0PATH=/usr/bin\0",
            prefix.display()
        );
        std::fs::write(d.join("environ"), env).unwrap();
    };
    mk(100, "wineserver", &prefix.join("pfx"));
    mk(101, "wineserver64", &prefix);
    mk(102, "wineserver", &other);
    mk(103, "game.exe", &prefix);
    std::fs::create_dir_all(proc.join("self")).unwrap();
    let mut pids = prefix_servers(&proc, &[prefix.clone(), prefix.join("pfx")]);
    pids.sort();
    assert_eq!(pids, [100, 101]);
}

#[test]
fn flatpak_missing_i386_command_uses_runtime_branch_and_install_scope() {
    let user_info = "\
[Application]
name=app.irori.Irori
runtime=org.gnome.Platform/x86_64/51

[Instance]
app-path=/home/user/.local/share/flatpak/app/app.irori.Irori/x86_64/master/active/files

[Extension org.freedesktop.Platform.Compat.i386]
directory=lib/i386-linux-gnu
version=26.08
";
    assert_eq!(
        flatpak_missing_i386_command(Some(user_info), false).as_deref(),
        Some("flatpak install --user flathub org.freedesktop.Platform.Compat.i386//26.08")
    );
    assert_eq!(flatpak_missing_i386_command(Some(user_info), true), None);

    let system_info = "\
[Instance]
app-path=/var/lib/flatpak/app/app.irori.Irori/x86_64/master/active/files

[Extension org.freedesktop.Platform.Compat.i386]
version=25.08
";
    assert_eq!(
        flatpak_missing_i386_command(Some(system_info), false).as_deref(),
        Some("flatpak install flathub org.freedesktop.Platform.Compat.i386//25.08")
    );
    assert_eq!(
        flatpak_missing_i386_command(None, false).as_deref(),
        Some(
            format!(
                "flatpak install --user flathub org.freedesktop.Platform.Compat.i386//{}",
                crate::mangohud::install::DEFAULT_FLATPAK_BRANCH
            )
            .as_str()
        )
    );
}

#[test]
fn cancelling_a_diagnostic_step_leaves_another_launch_running() {
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let id = GameId::new(Runner::Sideload, "test-cancel");
    let (_guard, launch) = backend.statuses.launch_guard(&id);
    for step in [
        DiagnosticStep::VerifyFiles,
        DiagnosticStep::Bundled(vec![]),
        DiagnosticStep::PrefixVerbs(vec![]),
    ] {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = backend
            .runtime()
            .block_on(backend.run_diagnostic_step(&id, step, cancel))
            .unwrap_err();
        assert_eq!(err.to_string(), "Cancelled");
        assert!(!launch.is_cancelled());
    }
}
