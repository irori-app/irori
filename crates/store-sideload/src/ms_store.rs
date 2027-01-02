//! Windows Microsoft Store / UWP / MSIX launch helpers for sideloaded apps.
//!
//! Launches packages through `rundll32.exe shell32.dll,ShellExec_RunDLL
//! shell:AppsFolder\<aumid>`, dynamically refreshes stale versioned
//! `WindowsApps` package folders on Windows, and attaches a [`SessionWatch`]
//! so playtime tracking and stopping work without wrapper scripts.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_core::cmd_spec::CommandSpec;
use irori_core::{GameWatch, LaunchPlan};

use crate::app::{SessionTrack, SideloadApp};
use crate::launch;
use crate::watch::SessionWatch;

/// Build a [`LaunchPlan`] for a sideloaded Microsoft Store app, resolving its
/// live package folder on Windows if the stored path is stale after a Store
/// update.
pub(crate) async fn launch_app(
    aumid: &str,
    app: &SideloadApp,
    settings: &irori_settings_schema::GameSettings,
) -> Result<LaunchPlan> {
    let track = launch::effective_track(&app.track, settings);
    let live_dir = if cfg!(windows) {
        let stored_ok = app.install_folder.as_deref().is_some_and(Path::is_dir);
        if stored_ok {
            app.install_folder.clone()
        } else {
            let wanted = aumid.to_string();
            irori_core::task::spawn_blocking(move || {
                irori_launchers_data::xbox::scan_store_apps_windows()
                    .into_iter()
                    .find(|s| s.aumid.eq_ignore_ascii_case(&wanted))
                    .map(|s| s.install_dir)
            })
            .await
            .ok()
            .flatten()
        }
    } else {
        app.install_folder.clone()
    };
    plan(
        aumid,
        live_dir.as_deref(),
        app.executable.as_deref(),
        &track,
    )
}

/// Launch a sideloaded Microsoft Store / UWP / MSIX app (Windows only): the
/// shell activates `shell:AppsFolder\<aumid>` and returns immediately, while
/// [`SessionWatch`] follows the configured override, the package folder, or the
/// package executable name for playtime tracking and stopping.
pub(crate) fn plan(
    aumid: &str,
    install_folder: Option<&Path>,
    executable: Option<&Path>,
    track: &SessionTrack,
) -> Result<LaunchPlan> {
    anyhow::ensure!(
        cfg!(windows),
        "Microsoft Store apps can only be launched on Windows"
    );
    let uri = irori_launchers_data::xbox::launch_uri_for_aumid(aumid);
    let watch = launch::watch_for_track(track).or_else(|| auto_watch(install_folder, executable));
    Ok(LaunchPlan {
        command: CommandSpec::new("rundll32.exe")
            .arg("shell32.dll,ShellExec_RunDLL")
            .arg(uri),
        track_wineserver: false,
        watch,
    })
}

pub(crate) fn auto_watch(
    install_folder: Option<&Path>,
    executable: Option<&Path>,
) -> Option<Arc<dyn GameWatch>> {
    if let Some(dir) = install_folder.filter(|p| !p.as_os_str().is_empty()) {
        return Some(Arc::new(SessionWatch::folder(
            dir.to_string_lossy().into_owned(),
        )));
    }
    let exe_name = executable
        .and_then(|p| p.to_str())
        .and_then(|raw| raw.rsplit(['\\', '/']).next())
        .map(str::trim)
        .filter(|n| {
            n.chars().count() >= crate::watch::MIN_PROCESS_QUERY_LEN
                && !n.eq_ignore_ascii_case("gamelaunchhelper.exe")
        })?;
    Some(Arc::new(SessionWatch::process(exe_name.to_string())))
}
