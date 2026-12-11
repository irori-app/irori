use std::ffi::OsString;

use super::*;

#[test]
fn setup_programs_are_told_by_their_marks() {
    let inno = [
        b"MZ\x90\x00".as_slice(),
        b"...Inno Setup Setup Data (6.2.0)",
    ]
    .concat();
    assert_eq!(classify("setup.exe", &inno), Some(Setup::Inno));
    let nsis = [b"MZ".as_slice(), b"\x00\x00NullsoftInst"].concat();
    assert_eq!(classify("game-setup.exe", &nsis), Some(Setup::Nsis));
    let nsis_alt = [b"MZ".as_slice(), b"\x00Nullsoft.NSIS"].concat();
    assert_eq!(classify("installer.exe", &nsis_alt), Some(Setup::Nsis));
    assert_eq!(classify("game.exe", b"MZ just a game"), None);
    assert_eq!(classify("readme.txt", b"Inno Setup"), None);
    assert_eq!(
        classify("game.msi", &[0xD0, 0xCF, 0x11, 0xE0, 0xA1]),
        Some(Setup::Msi)
    );
    assert_eq!(classify("game.msi", b"not ole"), None);
}

#[test]
fn ignores_uninstallers_and_redistributables() {
    let inno = [
        b"MZ\x90\x00".as_slice(),
        b"...Inno Setup Setup Data (6.2.0)",
    ]
    .concat();
    let nsis = [b"MZ".as_slice(), b"\x00\x00NullsoftInst"].concat();
    let tmp = tempfile::tempdir().unwrap();

    for name in [
        "unins000.exe",
        "unins001.exe",
        "Uninstall.exe",
        "game_uninstall.exe",
        "vcredist_x64.exe",
        "VC_redist.x64.exe",
        "DXSETUP.exe",
        "dxwebsetup.exe",
    ] {
        assert_eq!(classify(&name.to_ascii_lowercase(), &inno), None, "{name}");
        assert_eq!(classify(&name.to_ascii_lowercase(), &nsis), None, "{name}");
        let path = tmp.path().join(name);
        std::fs::write(&path, &inno).unwrap();
        assert_eq!(detect(&path, name), None, "{name}");
    }

    // A real game installer next to them is still detected.
    let setup_path = tmp.path().join("setup_game.exe");
    std::fs::write(&setup_path, &inno).unwrap();
    assert_eq!(detect(&setup_path, "setup_game.exe"), Some(Setup::Inno));
}

#[test]
fn silent_and_interactive_command_lines() {
    let (file, dir, log) = (
        Path::new("/g/.itch-download/7/setup.exe"),
        Path::new("/g/My Game"),
        Path::new("/g/.itch-download/7/setup.log"),
    );
    let inno_silent = command(Setup::Inno, file, dir, log, false, true);
    assert_eq!(inno_silent[0], "/g/.itch-download/7/setup.exe");
    assert!(inno_silent.contains(&r"/DIR=Z:\g\My Game".to_string()));
    assert!(inno_silent.contains(&r"/LOG=Z:\g\.itch-download\7\setup.log".to_string()));
    assert!(inno_silent.contains(&"/VERYSILENT".to_string()));
    assert!(inno_silent.contains(&"/SUPPRESSMSGBOXES".to_string()));

    let inno_interactive = command(Setup::Inno, file, dir, log, false, false);
    assert_eq!(inno_interactive[0], "/g/.itch-download/7/setup.exe");
    assert!(inno_interactive.contains(&r"/DIR=Z:\g\My Game".to_string()));
    assert!(inno_interactive.contains(&r"/LOG=Z:\g\.itch-download\7\setup.log".to_string()));
    assert!(!inno_interactive.contains(&"/VERYSILENT".to_string()));
    assert!(!inno_interactive.contains(&"/SUPPRESSMSGBOXES".to_string()));
    assert!(!inno_interactive.contains(&"/NOICONS".to_string()));
    assert!(!inno_interactive.contains(&"/SP-".to_string()));

    let nsis_silent = command(Setup::Nsis, file, dir, log, false, true);
    assert!(nsis_silent.contains(&"/S".to_string()));
    assert_eq!(nsis_silent.last().unwrap(), r"/D=Z:\g\My Game");

    let nsis_interactive = command(Setup::Nsis, file, dir, log, false, false);
    assert!(!nsis_interactive.contains(&"/S".to_string()));
    assert_eq!(nsis_interactive.last().unwrap(), r"/D=Z:\g\My Game");

    let msi_silent = command(
        Setup::Msi,
        Path::new("/g/x/game.msi"),
        dir,
        log,
        false,
        true,
    );
    assert_eq!(&msi_silent[..3], ["msiexec", "/i", r"Z:\g\x\game.msi"]);
    assert!(msi_silent.contains(&"/qn".to_string()));
    assert!(msi_silent.contains(&r"TARGETDIR=Z:\g\My Game".to_string()));

    let msi_interactive = command(
        Setup::Msi,
        Path::new("/g/x/game.msi"),
        dir,
        log,
        false,
        false,
    );
    assert!(!msi_interactive.contains(&"/qn".to_string()));
    assert!(msi_interactive.contains(&r"TARGETDIR=Z:\g\My Game".to_string()));
    assert!(msi_interactive.contains(&r"INSTALLDIR=Z:\g\My Game".to_string()));

    let native = command(
        Setup::Nsis,
        Path::new(r"C:\dl\setup.exe"),
        Path::new(r"C:\Games\My Game"),
        log,
        true,
        true,
    );
    assert_eq!(native.last().unwrap(), r"/D=C:\Games\My Game");
}

#[test]
fn native_nsis_command_spec_uses_raw_arg_for_dir_with_spaces() {
    let spec = command_spec(
        Setup::Nsis,
        Path::new(r"C:\dl\setup.exe"),
        Path::new(r"C:\Games\My Cool Game"),
        Path::new(r"C:\dl\setup.log"),
        true,
        true,
    );
    assert_eq!(spec.program, Path::new(r"C:\dl\setup.exe"));
    assert_eq!(spec.args, vec![OsString::from("/S")]);
    assert_eq!(
        spec.raw_args,
        vec![OsString::from(r"/D=C:\Games\My Cool Game")]
    );

    let interactive = command_spec(
        Setup::Nsis,
        Path::new(r"C:\dl\setup.exe"),
        Path::new(r"C:\Games\My Cool Game"),
        Path::new(r"C:\dl\setup.log"),
        true,
        false,
    );
    assert!(interactive.args.is_empty());
    assert_eq!(
        interactive.raw_args,
        vec![OsString::from(r"/D=C:\Games\My Cool Game")]
    );

    // Under Wine, `/D=` stays in regular args (passed to Wine's argv).
    let wine_spec = command_spec(
        Setup::Nsis,
        Path::new("/dl/setup.exe"),
        Path::new("/Games/My Cool Game"),
        Path::new("/dl/setup.log"),
        false,
        true,
    );
    assert!(wine_spec.raw_args.is_empty());
    assert_eq!(
        wine_spec.args,
        vec![
            OsString::from("/S"),
            OsString::from(r"/D=Z:\Games\My Cool Game"),
        ]
    );
}

#[test]
fn parses_inno_setup_install_dir_from_log() {
    let log = "\
2026-11-28 19:01:02.100   Log opened. (Time zone: UTC-03:00)\n\
2026-11-28 19:01:03.200   Creating directory: Z:\\mnt\\games\\Custom Folder\n\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\Custom Folder\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\Custom Folder\\data\\assets.pak\n\
2026-11-28 19:01:03.400   Dest filename: C:\\users\\steamuser\\Desktop\\Game.lnk\n\
2026-11-28 19:01:04.000   Directory for uninstall files: Z:\\mnt\\games\\Custom Folder\n\
";
    assert_eq!(
        parse_inno_install_dir(log, false, None),
        Some(PathBuf::from("/mnt/games/Custom Folder"))
    );

    // Without the uninstall-dir line, common parent of `Dest filename:` entries wins.
    let dest_only = "\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\My Repack\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\My Repack\\data\\pak0.bin\n\
2026-11-28 19:01:03.350   Dest filename: C:\\users\\u\\Temp\\is-123.tmp\\helper.dll\n\
";
    assert_eq!(
        parse_inno_install_dir(dest_only, false, None),
        Some(PathBuf::from("/mnt/games/My Repack"))
    );

    // Drive C inside a Wine prefix resolves into `<prefix>/drive_c`.
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx-root");
    std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
    let wine_c = "2026-11-28 19:01:03.250   Dest filename: C:\\Games\\CoolGame\\play.exe\n";
    assert_eq!(
        parse_inno_install_dir(wine_c, false, Some(&prefix)),
        Some(prefix.join("pfx/drive_c/Games/CoolGame"))
    );

    // Native Windows preserves the Windows path as-is.
    let native_log =
        "2026-11-28 19:01:04.000   Directory for uninstall files: D:\\Games\\Chosen Dir\n";
    assert_eq!(
        parse_inno_install_dir(native_log, true, None),
        Some(PathBuf::from(r"D:\Games\Chosen Dir"))
    );

    // UTF-16LE BOM logs decode cleanly.
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in native_log.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(
        parse_inno_install_dir(&decode_setup_log(&utf16), true, None),
        Some(PathBuf::from(r"D:\Games\Chosen Dir"))
    );
}

#[test]
fn inno_log_parser_handles_non_ascii_multibyte_lines_and_multidrive_dests() {
    // Non-ASCII lines where byte indices 14, 19, 23, and 30 fall inside UTF-8 chars
    // must never panic.
    let non_ascii = "\
2026-11-28 19:01:02.1é   Локализованная строка\n\
Распаковка файлов игры в целевую папку...\n\
正在安装游戏文件到目标目录中...\n\
Instalação em andamento com acentuação\n\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\Jogo\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\Jogo\\data\\pack.bin\n\
2026-11-28 19:01:03.350   Dest filename: C:\\ProgramData\\Jogo\\config.ini\n\
2026-11-28 19:01:03.400   Dest filename: C:\\users\\steamuser\\AppData\\Roaming\\Jogo\\prefs.cfg\n\
2026-11-28 19:01:03.450   Dest filename: D:\\Extras\\readme.txt\n\
";
    assert_eq!(
        parse_inno_install_dir(non_ascii, false, None),
        Some(PathBuf::from("/mnt/games/Jogo"))
    );
}

#[cfg(unix)]
#[test]
fn resolves_proton_s_drive_and_custom_wine_dosdevices_drives() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx-root");
    let drive_c = prefix.join("pfx/drive_c");
    let dosdevices = prefix.join("pfx/dosdevices");
    let external = tmp.path().join("external-nvme");
    std::fs::create_dir_all(&drive_c).unwrap();
    std::fs::create_dir_all(&dosdevices).unwrap();
    std::fs::create_dir_all(&external).unwrap();
    symlink("../drive_c", dosdevices.join("s:")).unwrap();
    symlink(&external, dosdevices.join("d:")).unwrap();

    let s_log = "2026-11-28 19:01:04.000   Directory for uninstall files: S:\\Games\\FitRepack\n";
    assert_eq!(
        parse_inno_install_dir(s_log, false, Some(&prefix)),
        Some(
            std::fs::canonicalize(&drive_c)
                .unwrap()
                .join("Games/FitRepack")
        )
    );

    let d_log = "2026-11-28 19:01:04.000   Dest filename: D:\\Library\\Game\\play.exe\n";
    assert_eq!(
        parse_inno_install_dir(d_log, false, Some(&prefix)),
        Some(
            std::fs::canonicalize(&external)
                .unwrap()
                .join("Library/Game")
        )
    );
}

#[test]
fn parses_suppressed_msgbox_runtime_error_from_inno_log() {
    let log = "\
2026-12-07 12:15:40.252   Setup version: Inno Setup version 5.6.1 (a)\r\n\
2026-12-07 12:15:40.267   -- DLL function import --\r\n\
2026-12-07 12:15:40.267   Function name: LoadSkin\r\n\
2026-12-07 12:15:40.267   DLL name: files:ISSkin.dll\r\n\
2026-12-07 12:15:40.267   Extracting temporary file: C:\\users\\steamuser\\AppData\\Local\\Temp\\is-2NA83.tmp\\ISSkin.dll\r\n\
2026-12-07 12:15:40.278   Importing the DLL function.\r\n\
2026-12-07 12:15:40.282   Failed to import the DLL function (126).\r\n\
2026-12-07 12:15:40.283   Defaulting to OK for suppressed message box (OK):\r\n\
                          Runtime Error (at -1:0):\r\n\
                          Cannot Import dll:C:\\users\\steamuser\\AppData\\Local\\Temp\\is-2NA83.tmp\\ISSkin.dll.\r\n\
2026-12-07 12:15:40.283   Deinitializing Setup.\r\n";

    assert!(inno_needs_mfc42(log));
    assert_eq!(
        parse_inno_error(log).as_deref(),
        Some(
            "Runtime Error (at -1:0): Cannot Import dll:C:\\users\\steamuser\\AppData\\Local\\Temp\\is-2NA83.tmp\\ISSkin.dll."
        )
    );
}

#[test]
fn parses_standard_msgbox_exception_and_multiple_boxes_in_inno_log() {
    let zoom_log = "\
2026-12-06 12:00:00.100   Log opened. (Time zone: UTC-03:00)\n\
2026-12-06 12:00:00.120   Setup version: Inno Setup version 5.5.9 (u)\n\
2026-12-06 12:00:00.200   Message box (OK):\n\
                          Setup was unable to create the directory \"Z:\\mnt\\games\\Game\".\n\
                          Error 5: Access is denied.\n\
2026-12-06 12:00:00.201   Defaulting to OK for suppressed message box (OK).\n\
2026-12-06 12:00:00.210   Deinitializing Setup.\n\
2026-12-06 12:00:00.220   Log closed.\n";
    assert!(!inno_needs_mfc42(zoom_log));
    assert_eq!(
        parse_inno_error(zoom_log).as_deref(),
        Some(
            "Setup was unable to create the directory \"Z:\\mnt\\games\\Game\". Error 5: Access is denied."
        )
    );

    let exception_inline = "\
2026-12-07 12:15:40.283   Exception message: Out of memory.\n\
2026-12-07 12:15:40.284   Deinitializing Setup.\n";
    assert_eq!(
        parse_inno_error(exception_inline).as_deref(),
        Some("Out of memory.")
    );

    let exception_msgbox = "\
2026-12-07 12:15:40.283   Exception message:\n\
2026-12-07 12:15:40.283   Message box (OK):\n\
                          Internal error: Expression error 'Could not call proc.'\n\
2026-12-07 12:15:40.284   Defaulting to OK for suppressed message box (OK).\n";
    assert_eq!(
        parse_inno_error(exception_msgbox).as_deref(),
        Some("Internal error: Expression error 'Could not call proc.'")
    );

    let two_boxes = "\
2026-12-07 12:15:40.100   Defaulting to Yes for suppressed message box (Yes/No):\n\
                          Install optional bonus files?\n\
2026-12-07 12:15:40.283   Defaulting to OK for suppressed message box (OK):\n\
                          Runtime Error (at 5:10):\n\
                          Out of disk space.\n\
2026-12-07 12:15:40.290   Deinitializing Setup.\n";
    assert_eq!(
        parse_inno_error(two_boxes).as_deref(),
        Some("Runtime Error (at 5:10): Out of disk space.")
    );

    let boilerplate_only = "\
2026-12-07 12:15:40.100   Log opened. (Time zone: UTC-03:00)\n\
2026-12-07 12:15:40.120   Setup version: Inno Setup version 5.6.1 (a)\n\
2026-12-07 12:15:40.283   Deinitializing Setup.\n\
2026-12-07 12:15:40.290   Log closed.\n";
    assert_eq!(parse_inno_error(boilerplate_only), None);
}

#[test]
fn detects_inno_mfc42_failures_across_isskin_variants_and_error_126() {
    assert!(inno_needs_mfc42(
        "Cannot Import dll:C:\\users\\steamuser\\Temp\\is-123.tmp\\ISSkinU.dll."
    ));
    assert!(inno_needs_mfc42(
        "2026-12-07 12:15:40.282   Failed to import the DLL function (126)."
    ));
    assert!(!inno_needs_mfc42(
        "Cannot Import dll:C:\\users\\steamuser\\Temp\\is-123.tmp\\custom.dll."
    ));
    assert!(!inno_needs_mfc42(
        "2026-12-07 12:15:40.282   Failed to import the DLL function (127)."
    ));
}

#[test]
fn detects_inno_wizard_abort_and_keeps_specific_error_over_eabort() {
    let wizard_abort_log = "\
2026-12-10 15:14:52.312   Log opened. (Time zone: UTC-08:00)\r\n\
2026-12-10 15:14:52.312   Setup version: Inno Setup version 6.2.1\r\n\
2026-12-10 15:14:52.316   Created temporary directory: C:\\users\\steamuser\\AppData\\Local\\Temp\\is-H3NM8.tmp\r\n\
2026-12-10 15:14:52.365   Failed to proceed to next wizard page; aborting.\r\n\
2026-12-10 15:14:52.365   Got EAbort exception.\r\n\
2026-12-10 15:14:52.365   Deinitializing Setup.\r\n\
2026-12-10 15:14:52.366   Log closed.\r\n";

    assert!(inno_needs_interactive(wizard_abort_log));
    assert_eq!(
        parse_inno_error(wizard_abort_log).as_deref(),
        Some("Failed to proceed to next wizard page; aborting.")
    );

    let eabort_only = "\
2026-12-10 15:14:52.365   Got EAbort exception.\r\n\
2026-12-10 15:14:52.365   Deinitializing Setup.\r\n";
    assert!(!inno_needs_interactive(eabort_only));
    assert_eq!(
        parse_inno_error(eabort_only).as_deref(),
        Some("Got EAbort exception.")
    );
}
