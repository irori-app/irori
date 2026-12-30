//! Registering an installed Xbox game's package with its Wine prefix before
//! launch.
//!
//! GDK games ask `windows.applicationmodel.dll` for their package identity,
//! and it reads `Software\Wine\Appx\RegisteredPackages` from the prefix. The
//! Nexus Runtime ships `package-registration.exe`, which reads the installed
//! MSIXVC container and writes those entries; Nexus Launcher runs it from its
//! Wine wrapper, but that wrapper only recognizes Xodus's launch-view and
//! package names, so Irori's launches never did. Without the entries AoE2:DE
//! says a running process is interfering with it and locks its menu behind
//! "TAMPERING DETECTED".
//!
//! The helper takes its own package identity from the `appxmanifest.xml`
//! beside it ([`LaunchView`] holds one) and `register-normal <root>
//! <container>` from the command line, so it runs from the view with the
//! game's install folder and package file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::RunOptions;
use irori_runtime::xbox::XboxRuntime;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::launch_view::LaunchView;

/// The helper starts a Wine session; this bounds a stuck one so a launch
/// never hangs on it.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The first word of the helper's report line:
/// `Nexus package registration hr=%08lx`.
const REPORT: &str = "Nexus package registration hr=";

/// The helper's name while it runs in the launch view.
const STAGED_HELPER: &str = ".irori-package-registration.exe";

/// Stamp persisted inside the compatibility data folder after a successful
/// `hr=00000000` registration so repeat launches skip spawning Wine when the
/// install root, MSIXVC container, runtime helper, and prefix registry are
/// unchanged.
const STAMP_FILE: &str = ".irori-package-registered.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RegistrationStamp {
    root: String,
    package: String,
    package_len: u64,
    package_mtime_secs: Option<u64>,
    package_mtime_nanos: Option<u32>,
    helper: String,
}

impl RegistrationStamp {
    async fn for_files(root: &Path, package: &Path, helper: &Path) -> Option<Self> {
        let meta = tokio::fs::metadata(package).await.ok()?;
        let (package_mtime_secs, package_mtime_nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or((None, None), |d| {
                (Some(d.as_secs()), Some(d.subsec_nanos()))
            });
        Some(Self {
            root: root.to_string_lossy().into_owned(),
            package: package.to_string_lossy().into_owned(),
            package_len: meta.len(),
            package_mtime_secs,
            package_mtime_nanos,
            helper: helper.to_string_lossy().into_owned(),
        })
    }
}

async fn is_already_registered(prefix: &Path, expected: &RegistrationStamp) -> bool {
    // If the prefix was wiped or recreated, `system.reg` is gone and we must
    // register again even if an older stamp survived outside `pfx/`.
    if tokio::fs::metadata(prefix.join("pfx/system.reg"))
        .await
        .map_or(true, |m| !m.is_file())
    {
        return false;
    }
    let Ok(bytes) = tokio::fs::read(prefix.join(STAMP_FILE)).await else {
        return false;
    };
    serde_json::from_slice::<RegistrationStamp>(&bytes)
        .ok()
        .is_some_and(|saved| saved == *expected)
}

async fn write_stamp(prefix: &Path, stamp: &RegistrationStamp) {
    let Ok(bytes) = serde_json::to_vec(stamp) else {
        return;
    };
    let target = prefix.join(STAMP_FILE);
    let tmp = prefix.join(format!("{STAMP_FILE}.tmp"));
    if tokio::fs::write(&tmp, bytes).await.is_ok()
        && tokio::fs::rename(&tmp, &target).await.is_err()
    {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
}

struct StagedFileGuard(PathBuf);

impl Drop for StagedFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn stage_helper(src: &Path, dst: &Path) -> Result<()> {
    if tokio::fs::hard_link(src, dst).await.is_ok() {
        return Ok(());
    }
    tokio::fs::copy(src, dst)
        .await
        .context("Could not stage the package registration helper")?;
    Ok(())
}

/// Register the package at `package` with `prefix` (the compatibility data
/// folder) before the game starts. `view` is its launch view and `root` the
/// install folder. Does nothing when the runtime ships no registration
/// helper or when the prefix already recorded an up-to-date registration.
/// Respects `cancel` and terminates the helper's process group on timeout or
/// cancellation.
pub async fn register_package(
    runtime: &XboxRuntime,
    view: &LaunchView,
    prefix: &Path,
    root: &Path,
    package: &Path,
    cancel: &CancellationToken,
    step: &(dyn Fn(&str) + Send + Sync),
) -> Result<()> {
    let Some(registration) = runtime.package_registration() else {
        return Ok(());
    };
    if cancel.is_cancelled() {
        bail!("Launch cancelled");
    }
    let stamp = RegistrationStamp::for_files(root, package, &registration.helper).await;
    if let Some(ref stamp) = stamp
        && is_already_registered(prefix, stamp).await
    {
        tracing::debug!(
            "Skipping Xbox package registration; prefix {} already matches stamp",
            prefix.display()
        );
        return Ok(());
    }
    step("Registering the game");
    let helper = view.path().join(STAGED_HELPER);
    stage_helper(&registration.helper, &helper).await?;
    let _guard = StagedFileGuard(helper.clone());

    let spec = registration_command(&helper, &registration.wine, prefix, root, package);
    let run_cancel = cancel.child_token();
    let timed_out = Arc::new(AtomicBool::new(false));
    let timeout_task = {
        let run_cancel = run_cancel.clone();
        let timed_out = timed_out.clone();
        irori_core::task::spawn(async move {
            tokio::time::sleep(TIMEOUT).await;
            timed_out.store(true, Ordering::SeqCst);
            run_cancel.cancel();
        })
    };
    let exec = irori_core_io::process::run(&spec, RunOptions::default().cancel(run_cancel)).await;
    timeout_task.abort();

    let outcome = if cancel.is_cancelled() {
        Err(anyhow::anyhow!(
            "Registering the Xbox package was cancelled"
        ))
    } else if timed_out.load(Ordering::SeqCst) {
        Err(anyhow::anyhow!("Registering the Xbox package timed out"))
    } else {
        exec.context("The Xbox package could not be registered")
            .and_then(|res| {
                res.check()
                    .context("The Xbox package could not be registered")
            })
            .and_then(|res| registration_status(&res.stdout))
    };

    if outcome.is_ok()
        && let Some(stamp) = stamp
    {
        write_stamp(prefix, &stamp).await;
    }
    outcome
}

/// The helper runs in the game's prefix with none of the game session's
/// injected variables, as Nexus Launcher runs it.
fn registration_command(
    helper: &Path,
    wine: &Path,
    prefix: &Path,
    root: &Path,
    package: &Path,
) -> CommandSpec {
    CommandSpec::new(wine)
        .arg(XboxRuntime::windows_path(helper))
        .arg("register-normal")
        .arg(XboxRuntime::windows_path(root))
        .arg(XboxRuntime::windows_path(package))
        .env(
            "WINEPREFIX",
            prefix.join("pfx").to_string_lossy().into_owned(),
        )
        .env_removes([
            "WINE_DLL_FILE_MAP",
            "WINE_EXE_FILE_MAP",
            "XODUS_SOCKET",
            "XODUS_BRIDGE_KEY",
            "XODUS_BRIDGE_PORT",
        ])
}

/// The outcome the helper reports (`hr=0` is success).
fn registration_status(output: &str) -> Result<()> {
    let report = output
        .lines()
        .find_map(|line| line.trim().strip_prefix(REPORT));
    let Some(report) = report else {
        bail!("The package registration helper printed no result");
    };
    let code = u32::from_str_radix(report.trim(), 16)
        .with_context(|| format!("The package registration helper printed {report:?}"))?;
    if code != 0 {
        bail!("The package registration helper failed (hr={code:08x})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_helper_runs_from_the_view_with_the_root_and_package() {
        let spec = registration_command(
            Path::new("/view/.irori-package-registration.exe"),
            Path::new("/runtime/files/bin/wine"),
            Path::new("/compat"),
            Path::new("/games/aoe2"),
            Path::new("/games/aoe2/.irori-xbox.msixvc"),
        );
        assert_eq!(spec.program, PathBuf::from("/runtime/files/bin/wine"));
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "Z:\\view\\.irori-package-registration.exe",
                "register-normal",
                "Z:\\games\\aoe2",
                "Z:\\games\\aoe2\\.irori-xbox.msixvc",
            ]
        );
        assert_eq!(spec.env["WINEPREFIX"], "/compat/pfx");
        assert!(spec.env_remove.iter().any(|v| v == "WINE_DLL_FILE_MAP"));
    }

    #[test]
    fn only_a_zero_hresult_is_success() {
        assert!(registration_status("Nexus package registration hr=00000000\n").is_ok());
        let failed = registration_status("Nexus package registration hr=80070005\n")
            .unwrap_err()
            .to_string();
        assert!(failed.contains("80070005"), "{failed}");
        assert!(registration_status("no report").is_err());
        assert!(registration_status("Nexus package registration hr=zz").is_err());
    }

    #[tokio::test]
    async fn registration_stamp_skips_repeat_launches_until_prefix_or_package_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("game");
        let prefix = tmp.path().join("compat");
        let helper = tmp.path().join("package-registration.exe");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(prefix.join("pfx")).unwrap();
        let package = root.join(".irori-xbox.msixvc");
        std::fs::write(&package, b"pkg-v1").unwrap();
        std::fs::write(&helper, b"MZ").unwrap();

        let stamp = RegistrationStamp::for_files(&root, &package, &helper)
            .await
            .unwrap();
        assert!(!is_already_registered(&prefix, &stamp).await);

        write_stamp(&prefix, &stamp).await;
        // Missing `pfx/system.reg` means the prefix has not been initialized yet.
        assert!(!is_already_registered(&prefix, &stamp).await);

        std::fs::write(prefix.join("pfx/system.reg"), b"WINE REGISTRY").unwrap();
        assert!(is_already_registered(&prefix, &stamp).await);

        // Updating the container invalidates the stamp.
        std::fs::write(&package, b"pkg-v2-longer").unwrap();
        let updated = RegistrationStamp::for_files(&root, &package, &helper)
            .await
            .unwrap();
        assert!(!is_already_registered(&prefix, &updated).await);

        // Removing `system.reg` (prefix recreated) also invalidates.
        std::fs::remove_file(prefix.join("pfx/system.reg")).unwrap();
        assert!(!is_already_registered(&prefix, &stamp).await);
    }

    #[tokio::test]
    async fn stage_helper_links_or_copies_and_drop_guard_cleans_up() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("package-registration.exe");
        let dst = tmp.path().join(STAGED_HELPER);
        std::fs::write(&src, b"MZ-helper").unwrap();
        {
            stage_helper(&src, &dst).await.unwrap();
            let _guard = StagedFileGuard(dst.clone());
            assert!(dst.is_file());
        }
        assert!(!dst.exists());
    }
}
