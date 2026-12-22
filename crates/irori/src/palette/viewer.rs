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
        | PaletteTarget::AppUpdate { .. }
        | PaletteTarget::AppUpdateTerminal => false,
        #[cfg(feature = "feature-emulators")]
        PaletteTarget::OpenEngine(..) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use irori_core::{GameId, Runner};
    use irori_ui::nav::Route;

    use super::*;

    #[test]
    fn viewer_mode_toggle_entry_and_action_filter() {
        irori_ui::i18n::register(crate::strings::CATALOGS);
        let (on_entry, on_target) = toggle_entry(false);
        let on_entry = on_entry.finish();
        assert!(matches!(on_target, PaletteTarget::ViewerMode(true)));
        assert_eq!(on_entry.label.as_ref(), "Turn on Viewer mode");
        assert!(on_entry.matches_text("viewer mode"));

        let (off_entry, off_target) = toggle_entry(true);
        let off_entry = off_entry.finish();
        assert!(matches!(off_target, PaletteTarget::ViewerMode(false)));
        assert_eq!(off_entry.label.as_ref(), "Exit Viewer mode");

        let gid = GameId::new(Runner::Gog, "hades");
        for (idx, blocked) in [
            PaletteTarget::Play(gid.clone()),
            PaletteTarget::InstallCopy(gid.clone()),
            PaletteTarget::AddToSteam(gid.clone()),
            PaletteTarget::RemoveFromSteam(gid.clone()),
            PaletteTarget::PlayAsPcGame(gid.clone()),
            #[cfg(feature = "feature-emulators")]
            PaletteTarget::OpenEngine("dolphin".into(), "Dolphin".into()),
            PaletteTarget::OpenLauncher(irori_ui::store_ports::launchers::LauncherKind::BattleNet),
            PaletteTarget::LauncherShortcut(
                irori_ui::store_ports::launchers::LauncherKind::BattleNet,
            ),
            PaletteTarget::LutrisScript,
            PaletteTarget::RemovePicked,
            PaletteTarget::UserAction(gid.clone(), 0),
            PaletteTarget::Troubleshoot(gid.clone()),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                !allowed_in_viewer_mode(&blocked),
                "blocked target #{idx} should be filtered out in Viewer mode"
            );
        }

        for (idx, allowed) in [
            PaletteTarget::Open(gid.clone()),
            PaletteTarget::OpenGameSettings(gid.clone()),
            PaletteTarget::Route(Route::Library),
            PaletteTarget::Refresh,
            PaletteTarget::ViewerMode(false),
            PaletteTarget::WorkOffline(true),
            PaletteTarget::Favourite(gid.clone(), true),
            PaletteTarget::EditMetadata(gid.clone()),
            PaletteTarget::EditPlaytime(gid),
            PaletteTarget::ManageCategories,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                allowed_in_viewer_mode(&allowed),
                "allowed target #{idx} should remain available in Viewer mode"
            );
        }
    }
}
