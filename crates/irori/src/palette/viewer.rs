//! Viewer mode command row and action filter for the command palette.

use gpui_kit::App;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;

use super::PaletteTarget;
use super::entry::Entry;
use crate::strings::english;

/// Mode-toggle rows (Work offline and Viewer mode) for the command palette.
pub(super) fn mode_entries(cx: &App) -> [(Entry, PaletteTarget); 2] {
    let offline = irori_ui::models::working_offline(cx);
    let key = if offline {
        "shell.palette.work_online"
    } else {
        "shell.palette.work_offline"
    };
    let offline_entry = Entry::new()
        .label(t(key))
        .english_label(english(key))
        .keywords([
            t("shell.palette.work_offline_keywords"),
            english("shell.palette.work_offline_keywords").into(),
        ])
        .icon(if offline {
            IconName::Wifi
        } else {
            IconName::WifiOff
        })
        .show_when_empty(true);
    [
        (offline_entry, PaletteTarget::WorkOffline(!offline)),
        toggle_entry(irori_ui::models::viewer_mode(cx)),
    ]
}

/// Command row that turns Viewer mode on or off from the Command Palette.
pub(super) fn toggle_entry(active: bool) -> (Entry, PaletteTarget) {
    let key = if active {
        "shell.palette.viewer_mode_off"
    } else {
        "shell.palette.viewer_mode_on"
    };
    let entry = Entry::new()
        .label(t(key))
        .english_label(english(key))
        .keywords([
            t("shell.palette.viewer_mode_keywords"),
            english("shell.palette.viewer_mode_keywords").into(),
        ])
        .icon(if active {
            IconName::EyeOff
        } else {
            IconName::Eye
        })
        .show_when_empty(true);
    (entry, PaletteTarget::ViewerMode(!active))
}

/// Whether `target` stays visible while Viewer mode is active.
pub(super) fn allowed_in_viewer_mode(target: &PaletteTarget) -> bool {
    !matches!(
        target,
        PaletteTarget::Play(_)
            | PaletteTarget::InstallCopy(_)
            | PaletteTarget::AddToSteam(_)
            | PaletteTarget::RemoveFromSteam(_)
            | PaletteTarget::PlayAsPcGame(_)
            | PaletteTarget::OpenEngine(..)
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
            | PaletteTarget::SteamPlay(_)
            | PaletteTarget::AppUpdate { .. }
            | PaletteTarget::AppUpdateTerminal
    )
}
