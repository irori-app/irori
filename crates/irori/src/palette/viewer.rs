//! Viewer mode command row and action filter for the command palette.

use gpui_kit::App;
use gpui_kit::assets::IconName;

use super::PaletteTarget;
use super::commands::cmd;
use super::entry::Entry;

/// Mode-toggle rows (Work offline and Viewer mode) for the command palette.
pub(super) fn mode_entries(cx: &App) -> [(Entry, PaletteTarget); 2] {
    let offline = irori_ui::models::working_offline(cx);
    let (key, icon) = if offline {
        ("shell.palette.work_online", IconName::Wifi)
    } else {
        ("shell.palette.work_offline", IconName::WifiOff)
    };
    let offline_entry = cmd(key, "shell.palette.work_offline_keywords", icon).show_when_empty(true);
    [
        (offline_entry, PaletteTarget::WorkOffline(!offline)),
        toggle_entry(irori_ui::models::viewer_mode(cx)),
    ]
}

/// Command row that turns Viewer mode on or off from the Command Palette.
pub(super) fn toggle_entry(active: bool) -> (Entry, PaletteTarget) {
    let (key, icon) = if active {
        ("shell.palette.viewer_mode_off", IconName::EyeOff)
    } else {
        ("shell.palette.viewer_mode_on", IconName::Eye)
    };
    let entry = cmd(key, "shell.palette.viewer_mode_keywords", icon).show_when_empty(true);
    (entry, PaletteTarget::ViewerMode(!active))
}

/// Whether `target` stays visible while Viewer mode is active.
pub(super) fn allowed_in_viewer_mode(target: &PaletteTarget) -> bool {
    match target {
        PaletteTarget::Play(_)
        | PaletteTarget::InstallCopy(_)
        | PaletteTarget::AddToSteam(_)
        | PaletteTarget::RemoveFromSteam(_)
        | PaletteTarget::PlayAsPcGame(_)
        | PaletteTarget::OpenLauncher(_)
        | PaletteTarget::LauncherShortcut(_)
        | PaletteTarget::LauncherWine(_)
        | PaletteTarget::LutrisScript
        | PaletteTarget::XboxOfflinePlay
        | PaletteTarget::Downloads(_)
        | PaletteTarget::RemovePicked
        | PaletteTarget::UserAction(..)
        | PaletteTarget::EditActions(_)
        | PaletteTarget::Troubleshoot(_)
        | PaletteTarget::ImportGogInstallers
        | PaletteTarget::ManageMods(_)
        | PaletteTarget::MoveToPrefix(_)
        | PaletteTarget::BackupPrefix(_)
        | PaletteTarget::PrefixSnapshots(_)
        | PaletteTarget::AppUpdate { .. }
        | PaletteTarget::AppUpdateTerminal => false,
        #[cfg(feature = "feature-wine")]
        PaletteTarget::NewWinePrefix => false,
        #[cfg(feature = "feature-emulators")]
        PaletteTarget::OpenEngine(..) => false,
        #[cfg(feature = "feature-extensions")]
        PaletteTarget::ExtensionCommand(_)
        | PaletteTarget::ExtensionSearchItem(_)
        | PaletteTarget::ExtensionCollection(_) => false,
        _ => true,
    }
}
