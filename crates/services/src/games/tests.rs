use super::lifecycle::{remove_prefix_dir, titles_in_prefix};
#[cfg(unix)]
use super::move_install::copy_dir;
use super::move_install::{Moved, holds_files, move_dir};
use super::windows_elevate::{
    ERROR_ELEVATION_REQUIRED, format_shell_execute_parameters, is_elevation_required,
};
use super::*;

#[cfg(test)]
mod platform_tests {
    use super::*;

    #[test]
    fn knows_save_folders_without_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!holds_files(&dir.path().join("missing")));
        std::fs::create_dir_all(dir.path().join("slot/empty")).unwrap();
        assert!(!holds_files(dir.path()), "folders alone are no saves");
        std::fs::write(dir.path().join("slot/1.sav"), "x").unwrap();
        assert!(holds_files(dir.path()));
    }

    #[test]
    fn moves_by_renaming_on_the_same_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/save.dat"), "x").unwrap();
        assert_eq!(move_dir(&src, &dst, &|_| {}).unwrap(), Moved::Renamed);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("data/save.dat")).unwrap(), b"x");
    }

    #[test]
    fn a_failed_move_leaves_the_source_whole() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Game");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.bin"), "a").unwrap();
        // The destination's parent is a file, so the move cannot even start.
        let file = dir.path().join("a-file");
        std::fs::write(&file, "").unwrap();
        assert!(move_dir(&src, &file.join("Game"), &|_| {}).is_err());
        assert!(src.join("a.bin").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_removes_what_it_wrote() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/a.bin"), "a").unwrap();
        let locked = src.join("data/z.bin");
        std::fs::write(&locked, "z").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&locked).is_ok() {
            return; // running as root: nothing is unreadable
        }
        assert!(copy_dir(&src, &dst, &|_| {}).is_err());
        assert!(!dst.exists(), "the partial copy is gone");
        assert!(src.join("data/a.bin").is_file(), "the source is untouched");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_prefix_other_games_play_in_names_them() {
        let others = vec![
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
            ("celeste".to_string(), PathBuf::from("/prefixes/shared/")),
            ("Doom".to_string(), PathBuf::from("/prefixes/doom")),
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
        ];
        assert_eq!(
            titles_in_prefix(others.clone().into_iter(), Path::new("/prefixes/shared")),
            ["celeste", "Hades"]
        );
        assert!(titles_in_prefix(others.into_iter(), Path::new("/prefixes/mine")).is_empty());
    }

    #[tokio::test]
    async fn uninstall_never_removes_shared_crossover_bottles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cxbottle.conf"), "[Bottle]").unwrap();
        std::fs::create_dir_all(dir.path().join("drive_c")).unwrap();
        let error = remove_prefix_dir(dir.path(), &irori_core::AppSettings::default())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("CrossOver"));
        assert!(dir.path().join("cxbottle.conf").exists());
    }
}

#[cfg(test)]
mod launch_tests {
    use super::{
        ERROR_ELEVATION_REQUIRED, failed_start, format_shell_execute_parameters,
        is_elevation_required, launch_sandbox, launch_steam_runtime, propagate_env_remove,
    };
    use irori_core::process::CommandSpec;
    use irori_core::{InstallPlatform, Runner, SandboxSettings};
    use std::process::ExitStatus;

    #[test]
    fn the_default_steam_runtime_leaves_emulators_alone() {
        let sniper = || Some("umu-sniper".to_string());
        for runner in [Runner::Gog, Runner::Sideload, Runner::Legendary] {
            assert_eq!(launch_steam_runtime(runner, false, sniper()), sniper());
        }
        assert_eq!(
            launch_steam_runtime(Runner::Emulation, false, sniper()),
            None
        );
        // A ROM's own choice is kept as it is.
        assert_eq!(
            launch_steam_runtime(Runner::Emulation, true, sniper()),
            sniper()
        );
    }

    #[test]
    fn the_default_sandbox_holds_only_games_it_can() {
        let on = SandboxSettings {
            no_network: true,
            no_home: false,
        };
        let off = SandboxSettings::default();
        let linux = cfg!(target_os = "linux");
        let windows_game = launch_sandbox(Runner::Gog, InstallPlatform::Windows, false, on);
        assert_eq!(windows_game, if linux { on } else { off });
        // ROMs, launchers' games, Steam's and web apps keep starting.
        for runner in [Runner::Emulation, Runner::Launchers, Runner::Steam] {
            assert_eq!(
                launch_sandbox(runner, InstallPlatform::Windows, false, on),
                off
            );
        }
        assert_eq!(
            launch_sandbox(Runner::Sideload, InstallPlatform::Browser, false, on),
            off
        );
        // A game's own choice is kept as it is.
        assert_eq!(
            launch_sandbox(Runner::Emulation, InstallPlatform::Windows, true, on),
            on
        );
    }

    fn exit(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            std::os::unix::process::ExitStatusExt::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            std::os::windows::process::ExitStatusExt::from_raw(code as u32)
        }
    }

    #[test]
    fn counts_only_unasked_quick_errors_as_failed_starts() {
        assert!(failed_start(Some(exit(1)), 2, false));
        assert!(failed_start(None, 30, false), "lost track of the process");
        assert!(!failed_start(Some(exit(0)), 1, false), "launchers exit 0");
        assert!(
            !failed_start(Some(exit(1)), 600, false),
            "played, then failed"
        );
        assert!(!failed_start(Some(exit(1)), 2, true), "the user stopped it");
        assert!(!failed_start(None, 2, true));
    }

    #[test]
    fn propagate_env_remove_appends_unique_keys_in_order() {
        let mut cmd = CommandSpec::new("/usr/bin/game").env_remove("MANGOHUD_CONFIG");
        propagate_env_remove(
            &mut cmd,
            &[
                "MANGOHUD_CONFIG".to_string(),
                "DISABLE_MANGOHUD".to_string(),
                "MTL_HUD_ALIGNMENT".to_string(),
                "DISABLE_MANGOHUD".to_string(),
            ],
        );
        assert_eq!(
            cmd.env_remove,
            vec!["MANGOHUD_CONFIG", "DISABLE_MANGOHUD", "MTL_HUD_ALIGNMENT"]
        );
    }

    #[test]
    fn detects_windows_elevation_required_error() {
        let err = anyhow::Error::new(std::io::Error::from_raw_os_error(ERROR_ELEVATION_REQUIRED))
            .context("failed to start setup.exe");
        assert!(is_elevation_required(&err));

        let other = anyhow::Error::new(std::io::Error::from_raw_os_error(2))
            .context("failed to start setup.exe");
        assert!(!is_elevation_required(&other));
        assert!(!is_elevation_required(&anyhow::anyhow!("plain error")));
    }

    #[test]
    fn formats_shell_execute_parameters_with_quoted_and_raw_args() {
        let spec = CommandSpec::new(r"C:\dl\setup.exe")
            .args(["/S", r"C:\My Folder\pkg.msi"])
            .raw_arg(r"/D=C:\Games\My Game");
        assert_eq!(
            format_shell_execute_parameters(&spec),
            r#"/S "C:\My Folder\pkg.msi" /D=C:\Games\My Game"#
        );

        let msi = CommandSpec::new("msiexec").args([
            "/i",
            r"C:\My Folder\game.msi",
            "/qn",
            "/norestart",
            r"INSTALLDIR=C:\Games\My Game",
            "",
        ]);
        assert_eq!(
            format_shell_execute_parameters(&msi),
            r#"/i "C:\My Folder\game.msi" /qn /norestart "INSTALLDIR=C:\Games\My Game" """#
        );
    }
}
