//! Save-backup sheets, Ludusavi status panel, `Saves >` submenu, and
//! Wine/Proton prefix backup, restore, and snapshot dialogs for Irori.

mod i18n;
pub mod prefix_backup;
pub mod save_backups;
pub mod save_backups_menu;

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, IntoElement as _, Window};
use irori_core::GameId;
use irori_services_backups::ludusavi::Source as LudusaviSource;
use irori_ui::hooks::backups::{
    BackupsHooks, LudusaviPanelHandle, LudusaviStatusInfo, SaveBackupsPanelHandle,
};

pub use i18n::CATALOGS;

/// Register the co-located backups translations and shared `ui.` catalog.
pub fn init() {
    i18n::register();
}

/// Construct the opaque [`SaveBackupsPanelHandle`] for Settings forms.
pub fn save_backups_panel_handle(
    id: GameId,
    embedded: bool,
    window: &mut Window,
    cx: &mut App,
) -> SaveBackupsPanelHandle {
    i18n::register();
    let entity =
        cx.new(|cx| save_backups::SaveBackupsPanel::new(id, window, cx).embedded(embedded));
    let e_missing = entity.clone();
    let e_history = entity.clone();
    let e_count = entity.clone();
    let e_summary = entity.clone();
    let e_render_hist = entity.clone();
    let e_obs = entity.clone();
    SaveBackupsPanelHandle {
        view: entity.into(),
        is_missing: Rc::new(move |cx| e_missing.read(cx).is_missing()),
        has_history: Rc::new(move |cx| e_history.read(cx).has_history()),
        backup_count: Rc::new(move |cx| e_count.read(cx).backup_count()),
        render_summary: Rc::new(move |cx| {
            e_summary
                .read(cx)
                .render_summary(e_summary.clone(), cx)
                .into_any_element()
        }),
        render_history: Rc::new(move |compact, cx| {
            e_render_hist
                .read(cx)
                .render_history(e_render_hist.clone(), compact, cx)
                .map(|el| el.into_any_element())
        }),
        observe: Rc::new(move |on_change, cx| cx.observe(&e_obs, move |_, cx| on_change(cx))),
    }
}

/// Construct the [`save_backups::LudusaviPanel`] wrapped in an opaque [`LudusaviPanelHandle`].
pub fn ludusavi_panel_handle(
    status_only: bool,
    window: &mut Window,
    cx: &mut App,
) -> LudusaviPanelHandle {
    i18n::register();
    let entity = cx.new(|cx| save_backups::LudusaviPanel::new(window, cx).status_only(status_only));
    let e_info = entity.clone();
    let e_obs = entity.clone();
    LudusaviPanelHandle {
        view: entity.into(),
        info: Rc::new(move |cx| {
            e_info.read(cx).info().map(|opt| {
                opt.map(|info| LudusaviStatusInfo {
                    version: info.version.clone(),
                    is_flatpak: info.source == LudusaviSource::Flatpak,
                    command: info.command.clone(),
                })
            })
        }),
        observe: Rc::new(move |on_change, cx| cx.observe(&e_obs, move |_, cx| on_change(cx))),
    }
}

/// Build the complete [`BackupsHooks`] table installed by the `irori` shell.
pub fn hooks() -> BackupsHooks {
    i18n::register();
    BackupsHooks {
        save_backups_panel: Some(Arc::new(save_backups_panel_handle)),
        ludusavi_panel: Some(Arc::new(ludusavi_panel_handle)),
        open_save_backups_sheet: Some(Arc::new(save_backups::open_save_backups_sheet)),
        back_up_now: Some(Arc::new(save_backups_menu::back_up_now)),
        open_save_folder: Some(Arc::new(save_backups_menu::open_save_folder)),
        toggle_auto_backup: Some(Arc::new(save_backups_menu::toggle_auto_backup)),
        populate_saves_submenu: Some(Arc::new(save_backups_menu::populate_saves_submenu)),
        open_backup_prefix_dialog: Some(Arc::new(prefix_backup::open_backup_prefix_dialog)),
        open_backup_game_prefix_dialog: Some(Arc::new(
            prefix_backup::open_backup_game_prefix_dialog,
        )),
        open_restore_prefix_picker: Some(Arc::new(prefix_backup::open_restore_prefix_picker)),
        open_restore_game_prefix_picker: Some(Arc::new(
            prefix_backup::open_restore_game_prefix_picker,
        )),
        open_restore_prefix_dialog: Some(Arc::new(prefix_backup::open_restore_prefix_dialog)),
        open_prefix_snapshots_dialog: Some(Arc::new(prefix_backup::open_prefix_snapshots_dialog)),
        open_game_prefix_snapshots_dialog: Some(Arc::new(
            prefix_backup::open_game_prefix_snapshots_dialog,
        )),
    }
}
