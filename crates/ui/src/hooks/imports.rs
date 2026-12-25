//! External-launcher imports, detection probes, RomM sync, and Steam VDF hooks.

use anyhow::Result;
use gpui_kit::App;

use crate::BackendTask;

use super::{
    Hooks, ImportSummary, LutrisSummary, RommSyncSummary, SteamCollectionsImportSummary,
    SteamLaunchState,
};

/// Import accounts, installs, settings and library data from Heroic.
pub fn import_from_heroic(cx: &mut App) -> BackendTask<Result<ImportSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_heroic.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import games and library data from Lutris.
pub fn import_from_lutris(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_lutris.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the programs set up in Bottles.
pub fn import_from_bottles(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_bottles.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the games set up in Faugus Launcher.
pub fn import_from_faugus(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_faugus.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the games of Playnite (Windows).
pub fn import_from_playnite(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_playnite.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Whether Bottles has a bottles folder on this computer (native or
/// Flatpak). A custom bottles folder is found by the import itself.
pub fn bottles_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Bottles,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether Faugus Launcher has a game list on this computer.
pub fn faugus_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Faugus,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether a Lutris library exists on this computer (native or Flatpak).
pub fn lutris_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Lutris,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether a Heroic installation with importable data exists.
pub fn heroic_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Heroic,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether RomM is enabled and connected; false without the hook.
pub fn romm_configured(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.romm_configured.as_ref())
        .is_some_and(|check| check(cx))
}

/// Trigger an on-demand RomM library sync; `None` without the hook (tests).
pub fn sync_romm(cx: &mut App) -> Option<BackendTask<Result<RommSyncSummary>>> {
    let hook = cx.try_global::<Hooks>().and_then(|h| h.sync_romm.clone())?;
    Some(hook(cx))
}

/// Inspect a Steam app's `localconfig.vdf` launch options and Steam running state.
pub fn steam_launch_state(
    app_id: String,
    cx: &mut App,
) -> Option<BackendTask<Result<SteamLaunchState>>> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_launch_state.clone())?;
    Some(f(app_id, cx))
}

/// Write `line` into a Steam app's `localconfig.vdf`, optionally closing Steam
/// first and relaunching it silently in the background (`-silent`).
pub fn apply_steam_launch(
    app_id: String,
    line: Option<String>,
    close_steam: bool,
    relaunch_silent: bool,
    cx: &mut App,
) -> Option<BackendTask<Result<()>>> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.apply_steam_launch.clone())?;
    Some(f(app_id, line, close_steam, relaunch_silent, cx))
}

/// Import Steam favourites and manual collections into Irori.
pub fn import_steam_collections(
    cx: &mut App,
) -> BackendTask<Result<SteamCollectionsImportSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_steam_collections.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("Steam import is not available"))),
    }
}
