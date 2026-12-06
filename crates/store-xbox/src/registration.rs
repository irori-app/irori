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

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CommandSpec;
use irori_runtime::xbox::XboxRuntime;

use crate::launch_view::LaunchView;

/// The helper starts a Wine session; this bounds a stuck one so a launch
/// never hangs on it.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The first word of the helper's report line:
/// `Nexus package registration hr=%08lx`.
const REPORT: &str = "Nexus package registration hr=";

/// The helper's name while it runs in the launch view.
const STAGED_HELPER: &str = ".irori-package-registration.exe";

/// Register the package at `package` with `prefix` (the compatibility data
/// folder) before the game starts. `view` is its launch view and `root` the
/// install folder. Does nothing when the runtime ships no registration
/// helper. Waits for the helper; call from an async task.
pub async fn register_package(
    runtime: &XboxRuntime,
    view: &LaunchView,
    prefix: &Path,
    root: &Path,
    package: &Path,
) -> Result<()> {
    let Some(registration) = runtime.package_registration() else {
        return Ok(());
    };
    let helper = view.path().join(STAGED_HELPER);
    tokio::fs::copy(&registration.helper, &helper)
        .await
        .context("Could not stage the package registration helper")?;
    let spec = registration_command(&helper, &registration.wine, prefix, root, package);
    let outcome = tokio::time::timeout(TIMEOUT, irori_core::process::output(&spec))
        .await
        .context("Registering the Xbox package timed out")
        .and_then(|output| output.context("The Xbox package could not be registered"))
        .and_then(|output| registration_status(&output));
    let _ = tokio::fs::remove_file(&helper).await;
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
}
