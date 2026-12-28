use std::path::Path;
#[cfg(unix)]
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
use irori_core::Paths;
#[cfg(unix)]
use irori_settings_schema::AppSettings;
use irori_settings_schema::OpContext;

use super::*;

const ISSKIN_SETUP_LOG: &str = "\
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

#[cfg(unix)]
fn isolate_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root = std::env::temp_dir().join(format!("irori-itch-setup-{}", std::process::id()));
        Paths::init(Paths::under(&root));
    });
}

fn ok_result() -> ExecResult {
    ExecResult {
        code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
        aborted: false,
    }
}

fn ntsync_fail_result() -> ExecResult {
    ExecResult {
        code: Some(1),
        stdout: String::new(),
        stderr: "ntsync: up and running.\n".into(),
        aborted: false,
    }
}

#[test]
fn reexports_runtime_setup_detection_and_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let inno = tmp.path().join("setup.exe");
    std::fs::write(&inno, [b"MZ\x90\x00".as_slice(), b"...Inno Setup"].concat()).unwrap();
    assert_eq!(detect(&inno, "setup.exe"), Some(Setup::Inno));

    let unins = tmp.path().join("unins000.exe");
    std::fs::write(
        &unins,
        [b"MZ\x90\x00".as_slice(), b"...Inno Setup"].concat(),
    )
    .unwrap();
    assert_eq!(detect(&unins, "unins000.exe"), None);

    let argv = command(
        Setup::Nsis,
        Path::new(r"C:\dl\setup.exe"),
        Path::new(r"C:\Games\My Game"),
        Path::new(r"C:\dl\setup.log"),
        true,
        true,
    );
    assert_eq!(argv.last().unwrap(), r"/D=C:\Games\My Game");
}

#[tokio::test]
async fn installs_mfc42_and_retries_when_inno_fails_to_load_isskin() {
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let setup_runs = AtomicUsize::new(0);
    let mfc42_runs = AtomicUsize::new(0);
    let innoextract_runs = AtomicUsize::new(0);
    let log_path = staging.join("setup.log");

    run_setup_with(
        Setup::Inno,
        &installer,
        &dir,
        &staging,
        false,
        &OpContext::detached(),
        |_argv| {
            let attempt = setup_runs.fetch_add(1, Ordering::SeqCst);
            let log_path = log_path.clone();
            let dir = dir.clone();
            async move {
                if attempt == 0 {
                    std::fs::write(&log_path, ISSKIN_SETUP_LOG).unwrap();
                    Ok(ntsync_fail_result())
                } else {
                    std::fs::write(
                        &log_path,
                        "2026-12-07 12:16:00.000   Installation succeeded.\n",
                    )
                    .unwrap();
                    std::fs::write(dir.join("Grimoire.exe"), b"MZ game").unwrap();
                    Ok(ok_result())
                }
            }
        },
        || {
            mfc42_runs.fetch_add(1, Ordering::SeqCst);
            async { Ok(ok_result()) }
        },
        || {
            innoextract_runs.fetch_add(1, Ordering::SeqCst);
            async { InnoExtractOutcome::Fallback }
        },
    )
    .await
    .unwrap();

    assert_eq!(setup_runs.load(Ordering::SeqCst), 2);
    assert_eq!(mfc42_runs.load(Ordering::SeqCst), 1);
    assert_eq!(innoextract_runs.load(Ordering::SeqCst), 0);
    assert!(dir.join("Grimoire.exe").is_file());
}

#[tokio::test]
async fn falls_back_to_innoextract_when_winetricks_mfc42_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let setup_runs = AtomicUsize::new(0);
    let mfc42_runs = AtomicUsize::new(0);
    let innoextract_runs = AtomicUsize::new(0);
    let log_path = staging.join("setup.log");

    run_setup_with(
        Setup::Inno,
        &installer,
        &dir,
        &staging,
        false,
        &OpContext::detached(),
        |_argv| {
            setup_runs.fetch_add(1, Ordering::SeqCst);
            let log_path = log_path.clone();
            async move {
                std::fs::write(&log_path, ISSKIN_SETUP_LOG).unwrap();
                Ok(ntsync_fail_result())
            }
        },
        || {
            mfc42_runs.fetch_add(1, Ordering::SeqCst);
            async { anyhow::bail!("winetricks offline") }
        },
        || {
            innoextract_runs.fetch_add(1, Ordering::SeqCst);
            let dest = dir.clone();
            async move {
                std::fs::write(dest.join("Grimoire.exe"), b"MZ extracted").unwrap();
                InnoExtractOutcome::Extracted
            }
        },
    )
    .await
    .unwrap();

    assert_eq!(setup_runs.load(Ordering::SeqCst), 1);
    assert_eq!(mfc42_runs.load(Ordering::SeqCst), 1);
    assert_eq!(innoextract_runs.load(Ordering::SeqCst), 1);
    assert!(dir.join("Grimoire.exe").is_file());
}

#[tokio::test]
async fn reports_real_inno_setup_log_error_instead_of_ntsync_chatter() {
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let log_path = staging.join("setup.log");
    let err = run_setup_with(
        Setup::Inno,
        &installer,
        &dir,
        &staging,
        false,
        &OpContext::detached(),
        |_argv| {
            let log_path = log_path.clone();
            async move {
                std::fs::write(&log_path, ISSKIN_SETUP_LOG).unwrap();
                Ok(ntsync_fail_result())
            }
        },
        || async {
            Ok(ExecResult {
                code: Some(1),
                stderr: "cabextract missing".into(),
                ..Default::default()
            })
        },
        || async { InnoExtractOutcome::Fallback },
    )
    .await
    .unwrap_err();

    let msg = format!("{err:#}");
    assert!(msg.contains("Runtime Error (at -1:0):"), "{msg}");
    assert!(msg.contains("Cannot Import dll:"), "{msg}");
    assert!(msg.contains("ISSkin.dll"), "{msg}");
    assert!(!msg.contains("ntsync: up and running."), "{msg}");
}

#[tokio::test]
async fn skips_mfc42_retry_on_unrelated_inno_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("Setup.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let mfc42_runs = AtomicUsize::new(0);
    let log_path = staging.join("setup.log");
    let err = run_setup_with(
        Setup::Inno,
        &installer,
        &dir,
        &staging,
        false,
        &OpContext::detached(),
        |_argv| {
            let log_path = log_path.clone();
            async move {
                std::fs::write(
                    &log_path,
                    "2026-12-07 12:15:40.283   Message box (OK):\n                          Error 5: Access is denied.\n2026-12-07 12:15:40.284   Deinitializing Setup.\n",
                )
                .unwrap();
                Ok(ntsync_fail_result())
            }
        },
        || {
            mfc42_runs.fetch_add(1, Ordering::SeqCst);
            async { Ok(ok_result()) }
        },
        || async { InnoExtractOutcome::Fallback },
    )
    .await
    .unwrap_err();

    assert_eq!(mfc42_runs.load(Ordering::SeqCst), 0);
    let msg = format!("{err:#}");
    assert!(msg.contains("Error 5: Access is denied."), "{msg}");
}

#[tokio::test]
async fn respects_cancellation_during_winetricks_without_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let innoextract_runs = AtomicUsize::new(0);
    let log_path = staging.join("setup.log");
    let ctx = OpContext::detached();
    let cancel = ctx.cancel.clone();

    let err = run_setup_with(
        Setup::Inno,
        &installer,
        &dir,
        &staging,
        false,
        &ctx,
        |_argv| {
            let log_path = log_path.clone();
            async move {
                std::fs::write(&log_path, ISSKIN_SETUP_LOG).unwrap();
                Ok(ntsync_fail_result())
            }
        },
        || {
            let cancel = cancel.clone();
            async move {
                cancel.cancel();
                Ok(ExecResult {
                    aborted: true,
                    ..Default::default()
                })
            }
        },
        || {
            innoextract_runs.fetch_add(1, Ordering::SeqCst);
            async { InnoExtractOutcome::Extracted }
        },
    )
    .await
    .unwrap_err();

    assert_eq!(innoextract_runs.load(Ordering::SeqCst), 0);
    assert!(err.to_string().contains("cancelled"), "{err:#}");
}

#[cfg(unix)]
#[tokio::test]
async fn innoextract_fallback_moves_app_files_and_logs_skipped_steps() {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    let install_log = tmp.path().join("install.log");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();
    // Stale partial file from the failed setup run should be replaced cleanly.
    std::fs::write(dir.join("stale.tmp"), b"leftover").unwrap();

    let fake_innoextract = tmp.path().join("fake-innoextract");
    std::fs::write(
        &fake_innoextract,
        r#"#!/bin/sh
out=""
while [ $# -gt 0 ]; do
    if [ "$1" = "--output-dir" ]; then
        out="$2"
        shift 2
    else
        shift
    fi
done
mkdir -p "$out/app/data" "$out/sys"
printf 'MZ grimoire' > "$out/app/Grimoire.exe"
printf 'assets' > "$out/app/data/world.dat"
printf 'ignored' > "$out/sys/redist.dll"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_innoextract, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut ctx = OpContext::detached();
    ctx.log_file = Some(install_log.clone());

    let outcome = try_innoextract_with_program(
        &fake_innoextract,
        &installer,
        &dir,
        &staging,
        &AppSettings::default(),
        &ctx,
    )
    .await;

    assert_eq!(outcome, InnoExtractOutcome::Extracted);
    assert_eq!(
        std::fs::read(dir.join("Grimoire.exe")).unwrap(),
        b"MZ grimoire"
    );
    assert_eq!(
        std::fs::read(dir.join("data/world.dat")).unwrap(),
        b"assets"
    );
    assert!(!dir.join("stale.tmp").exists());
    assert!(!dir.join("sys").exists());
    assert!(!staging.join(".innoextract").exists());

    let log_text = std::fs::read_to_string(&install_log).unwrap();
    assert!(
        log_text.contains("[Run] steps and registry entries were skipped"),
        "{log_text}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn innoextract_fallback_rejects_empty_extraction() {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let staging = tmp.path().join("staging");
    let dir = tmp.path().join("game");
    let installer = staging.join("SetupGrimoire.exe");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&installer, b"MZ...Inno Setup").unwrap();

    let fake_innoextract = tmp.path().join("fake-innoextract-empty");
    std::fs::write(&fake_innoextract, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_innoextract, std::fs::Permissions::from_mode(0o755)).unwrap();

    let outcome = try_innoextract_with_program(
        &fake_innoextract,
        &installer,
        &dir,
        &staging,
        &AppSettings::default(),
        &OpContext::detached(),
    )
    .await;

    assert_eq!(outcome, InnoExtractOutcome::Fallback);
    assert!(!staging.join(".innoextract").exists());
}
