use std::sync::{Arc, Mutex};

use super::*;

const WIZARD_ABORT_LOG: &str = "\
2026-12-10 15:14:52.312   Log opened. (Time zone: UTC-08:00)\r\n\
2026-12-10 15:14:52.312   Setup version: Inno Setup version 6.2.1\r\n\
2026-12-10 15:14:52.316   Created temporary directory: C:\\users\\steamuser\\AppData\\Local\\Temp\\is-H3NM8.tmp\r\n\
2026-12-10 15:14:52.365   Failed to proceed to next wizard page; aborting.\r\n\
2026-12-10 15:14:52.365   Got EAbort exception.\r\n\
2026-12-10 15:14:52.365   Deinitializing Setup.\r\n\
2026-12-10 15:14:52.366   Log closed.\r\n";

fn exec_result(code: i32) -> ExecResult {
    ExecResult {
        code: Some(code),
        stdout: String::new(),
        stderr: String::new(),
        aborted: false,
    }
}

#[test]
fn picks_setup_exe_among_multiple_executables() {
    let candidates = vec![
        PathBuf::from("/staging/vcredist_x86.exe"),
        PathBuf::from("/staging/ubersoldier_config.exe"),
        PathBuf::from("/staging/ubersoldier_patch_setup.exe"),
        PathBuf::from("/staging/setup_ubersoldier_1.0.exe"),
    ];
    assert_eq!(
        pick_installer_exe(&candidates),
        Some(&PathBuf::from("/staging/setup_ubersoldier_1.0.exe"))
    );

    let zoom_and_helper = vec![
        PathBuf::from("/staging/manual_viewer.exe"),
        PathBuf::from("/staging/zoom_ubersoldier2.exe"),
    ];
    assert_eq!(
        pick_installer_exe(&zoom_and_helper),
        Some(&PathBuf::from("/staging/zoom_ubersoldier2.exe"))
    );

    assert_eq!(pick_installer_exe(&[]), None);
}

#[test]
fn installer_argv_handles_inno_nsis_and_unknown() {
    let exe = Path::new("/g/.zoom-download/1/setup.exe");
    let dir = Path::new("/g/My Game");
    let inf = Path::new("/g/.zoom-download/1/zoom_installer.inf");
    let log = Path::new("/g/.zoom-download/1/installer.log");

    let inno = installer_argv(InstallerKind::InnoSetup, exe, dir, Some(inf), log, true);
    assert_eq!(inno[0], "/g/.zoom-download/1/setup.exe");
    assert!(inno.contains(&"/VERYSILENT".to_string()));
    assert!(inno.contains(&"/SUPPRESSMSGBOXES".to_string()));
    assert!(inno.contains(&"/SP-".to_string()));
    assert!(
        inno.contains(
            &(if cfg!(windows) {
                r"/DIR=\g\My Game"
            } else {
                r"/DIR=Z:\g\My Game"
            })
            .to_string()
        )
    );
    assert!(
        inno.contains(
            &(if cfg!(windows) {
                r"/LOADINF=\g\.zoom-download\1\zoom_installer.inf"
            } else {
                r"/LOADINF=Z:\g\.zoom-download\1\zoom_installer.inf"
            })
            .to_string()
        )
    );

    let inno_retry = installer_argv(InstallerKind::InnoSetup, exe, dir, None, log, true);
    assert!(inno_retry.contains(&"/VERYSILENT".to_string()));
    assert!(!inno_retry.iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(inno_retry.iter().any(|a| a.starts_with("/LOG=")));

    let inno_interactive = installer_argv(InstallerKind::InnoSetup, exe, dir, None, log, false);
    assert!(!inno_interactive.contains(&"/VERYSILENT".to_string()));
    assert!(!inno_interactive.contains(&"/SUPPRESSMSGBOXES".to_string()));
    assert!(!inno_interactive.iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(inno_interactive.contains(&"/NORESTART".to_string()));
    assert!(inno_interactive.contains(&"/NOICONS".to_string()));
    assert!(inno_interactive.contains(&"/SP-".to_string()));
    assert!(inno_interactive.iter().any(|a| a.starts_with("/DIR=")));
    assert!(inno_interactive.iter().any(|a| a.starts_with("/LOG=")));

    let nsis = installer_argv(
        InstallerKind::Nsis,
        Path::new("/s.exe"),
        Path::new("/g/x"),
        Some(inf),
        log,
        true,
    );
    assert_eq!(
        nsis,
        vec![
            "/s.exe",
            "/S",
            if cfg!(windows) {
                r"/D=\g\x"
            } else {
                r"/D=Z:\g\x"
            }
        ]
    );

    // Unknown installers must not receive Inno Setup flags.
    let unknown = installer_argv(InstallerKind::Unknown, exe, dir, Some(inf), log, true);
    assert_eq!(unknown, vec!["/g/.zoom-download/1/setup.exe"]);
}

#[test]
fn retries_inno_setup_only_on_exit_code_1_with_loadinf() {
    assert!(should_retry_without_loadinf(
        InstallerKind::InnoSetup,
        true,
        Some(1),
        false,
        None,
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::InnoSetup,
        true,
        Some(1),
        false,
        Some(WIZARD_ABORT_LOG),
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::InnoSetup,
        false,
        Some(1),
        false,
        None,
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::InnoSetup,
        true,
        Some(2),
        false,
        None,
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::InnoSetup,
        true,
        Some(1),
        true,
        None,
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::Nsis,
        true,
        Some(1),
        false,
        None,
    ));
    assert!(!should_retry_without_loadinf(
        InstallerKind::Unknown,
        true,
        Some(1),
        false,
        None,
    ));
}

#[test]
fn retries_inno_setup_interactively_only_on_wizard_abort() {
    assert!(should_retry_interactive(
        InstallerKind::InnoSetup,
        Some(1),
        false,
        Some(WIZARD_ABORT_LOG),
    ));
    assert!(!should_retry_interactive(
        InstallerKind::InnoSetup,
        Some(1),
        true,
        Some(WIZARD_ABORT_LOG),
    ));
    assert!(!should_retry_interactive(
        InstallerKind::InnoSetup,
        Some(2),
        false,
        Some(WIZARD_ABORT_LOG),
    ));
    assert!(!should_retry_interactive(
        InstallerKind::InnoSetup,
        Some(1),
        false,
        Some("Error 5: Access is denied."),
    ));
    assert!(!should_retry_interactive(
        InstallerKind::Nsis,
        Some(1),
        false,
        Some(WIZARD_ABORT_LOG),
    ));
}

#[test]
fn decodes_utf16le_installer_log_and_extracts_error_summary() {
    let log_text = "\
2026-12-06 12:00:00.100   Log opened. (Time zone: UTC-03:00)\r\n\
2026-12-06 12:00:00.120   Setup version: Inno Setup version 5.5.9 (u)\r\n\
2026-12-06 12:00:00.130   Original Setup EXE: Z:\\mnt\\games\\setup.exe\r\n\
2026-12-06 12:00:00.200   Message box (OK):\r\n\
                          Setup was unable to create the directory \"Z:\\mnt\\games\\UberSoldier\".\r\n\
                          Error 5: Access is denied.\r\n\
2026-12-06 12:00:00.201   Defaulting to OK for suppressed message box (OK).\r\n\
2026-12-06 12:00:00.210   Deinitializing Setup.\r\n\
2026-12-06 12:00:00.220   Log closed.\r\n";

    let mut utf16le = vec![0xFF, 0xFE];
    for unit in log_text.encode_utf16() {
        utf16le.extend_from_slice(&unit.to_le_bytes());
    }

    let decoded = decode_installer_log(&utf16le);
    assert!(decoded.contains("Error 5: Access is denied."));
    assert_eq!(
        installer_log_error(&decoded).as_deref(),
        Some(
            "Setup was unable to create the directory \"Z:\\mnt\\games\\UberSoldier\". Error 5: Access is denied."
        )
    );
}

#[tokio::test]
async fn wizard_abort_skips_silent_retry_and_falls_back_to_interactive() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("UberSoldier-English-Setup-1.2.exe");
    let install_path = tmp.path().join("ubersoldier");
    let inf_path = tmp.path().join("zoom_installer.inf");
    let installer_log = tmp.path().join("installer.log");
    let ctx = OpContext::detached();

    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = calls.clone();
    let log_path = installer_log.clone();

    let (res, _decoded) = run_installer_with_retries(
        InstallerKind::InnoSetup,
        &exe,
        &install_path,
        Some(&inf_path),
        &installer_log,
        &ctx,
        move |argv| {
            let calls = calls_ref.clone();
            let log_path = log_path.clone();
            async move {
                let attempt = {
                    let mut guard = calls.lock().unwrap();
                    guard.push(argv);
                    guard.len()
                };
                if attempt == 1 {
                    tokio::fs::write(&log_path, WIZARD_ABORT_LOG).await.unwrap();
                    Ok(exec_result(1))
                } else {
                    tokio::fs::write(
                        &log_path,
                        "2026-12-10 15:15:00.000   Installation process succeeded.\r\n",
                    )
                    .await
                    .unwrap();
                    Ok(exec_result(0))
                }
            }
        },
    )
    .await
    .unwrap();

    assert!(res.success());
    let recorded = calls.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert!(recorded[0].contains(&"/VERYSILENT".to_string()));
    assert!(recorded[0].iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(!recorded[1].contains(&"/VERYSILENT".to_string()));
    assert!(!recorded[1].contains(&"/SUPPRESSMSGBOXES".to_string()));
    assert!(!recorded[1].iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(recorded[1].iter().any(|a| a.starts_with("/DIR=")));
}

#[tokio::test]
async fn loadinf_failure_retries_silent_then_interactive_if_wizard_aborts() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("setup.exe");
    let install_path = tmp.path().join("game");
    let inf_path = tmp.path().join("zoom_installer.inf");
    let installer_log = tmp.path().join("installer.log");
    let ctx = OpContext::detached();

    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = calls.clone();
    let log_path = installer_log.clone();

    let (res, _decoded) = run_installer_with_retries(
        InstallerKind::InnoSetup,
        &exe,
        &install_path,
        Some(&inf_path),
        &installer_log,
        &ctx,
        move |argv| {
            let calls = calls_ref.clone();
            let log_path = log_path.clone();
            async move {
                let attempt = {
                    let mut guard = calls.lock().unwrap();
                    guard.push(argv);
                    guard.len()
                };
                match attempt {
                    1 => Ok(exec_result(1)),
                    2 => {
                        tokio::fs::write(&log_path, WIZARD_ABORT_LOG).await.unwrap();
                        Ok(exec_result(1))
                    }
                    _ => Ok(exec_result(0)),
                }
            }
        },
    )
    .await
    .unwrap();

    assert!(res.success());
    let recorded = calls.lock().unwrap();
    assert_eq!(recorded.len(), 3);
    assert!(recorded[0].contains(&"/VERYSILENT".to_string()));
    assert!(recorded[0].iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(recorded[1].contains(&"/VERYSILENT".to_string()));
    assert!(!recorded[1].iter().any(|a| a.starts_with("/LOADINF=")));
    assert!(!recorded[2].contains(&"/VERYSILENT".to_string()));
    assert!(!recorded[2].contains(&"/SUPPRESSMSGBOXES".to_string()));
}

#[tokio::test]
async fn non_wizard_error_does_not_open_interactive_installer() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("setup.exe");
    let install_path = tmp.path().join("game");
    let installer_log = tmp.path().join("installer.log");
    let ctx = OpContext::detached();

    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = calls.clone();
    let log_path = installer_log.clone();

    let (res, decoded) = run_installer_with_retries(
        InstallerKind::InnoSetup,
        &exe,
        &install_path,
        None,
        &installer_log,
        &ctx,
        move |argv| {
            let calls = calls_ref.clone();
            let log_path = log_path.clone();
            async move {
                calls.lock().unwrap().push(argv);
                tokio::fs::write(
                    &log_path,
                    "2026-12-10 15:14:52.365   Message box (OK):\r\n                          Error 5: Access is denied.\r\n",
                )
                .await
                .unwrap();
                Ok(exec_result(1))
            }
        },
    )
    .await
    .unwrap();

    assert!(!res.success());
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(
        decoded.as_deref().and_then(installer_log_error).as_deref(),
        Some("Error 5: Access is denied.")
    );
}
