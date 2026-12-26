//! "Removed games" dialog for [`super::RommDetailPanel`]: lists the RomM games
//! removed from the library with their platform, searchable, and restores
//! them one by one or all at once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, Entity, SharedString, WeakEntity, Window};
use irori_ui::components::{
    RestoreListDialog, RestoreListDialogSpec, RestoreListLabels, RestoreListRow,
    open_restore_list_dialog,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::RommExcludedGame;

use super::RommDetailPanel;
use crate::common::{notify_error, notify_success};

fn build_row(game: &RommExcludedGame) -> RestoreListRow {
    let title: SharedString = match game.title.as_deref() {
        Some(title) => title.to_string().into(),
        None => t_args(
            "manage.romm.removed.unidentified",
            &[("id", &game.rom_id.to_string())],
        ),
    };
    let platform: SharedString = match game.platform_name.as_deref() {
        Some(name) => name.to_string().into(),
        None => t("manage.romm.removed.unknown_platform"),
    };
    RestoreListRow::new(
        game.rom_id.to_string(),
        title,
        None,
        platform,
        game.title.is_none(),
    )
}

fn restore_one(
    row_id: SharedString,
    dialog: Entity<RestoreListDialog>,
    panel: WeakEntity<RommDetailPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let Ok(rom_id) = row_id.parse::<u64>() else {
        return;
    };
    let Some(emu) = crate::emulation_store(cx) else {
        return;
    };
    let task = irori_ui::run(
        cx,
        async move { emu.restore_romm_excluded_game(rom_id).await },
    );
    let weak = dialog.downgrade();
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(err) = weak.update_in(cx, |this, window, cx| {
                let back_now = match result {
                    Ok(back_now) => back_now,
                    Err(err) => {
                        this.finish_restore(std::slice::from_ref(&row_id), false, window, cx);
                        notify_error(t("manage.romm.restore_failed"), &err, window, cx);
                        return;
                    }
                };
                let removed = this.finish_restore(std::slice::from_ref(&row_id), true, window, cx);
                let Some(row) = removed.first() else {
                    return;
                };
                let title = row.title.as_ref();
                let message = if back_now {
                    t_args("manage.romm.removed.restored_now", &[("title", title)])
                } else {
                    t_args(
                        "manage.romm.removed.restored_next_sync",
                        &[("title", title)],
                    )
                };
                notify_success(message, window, cx);
                if let Err(err) = panel.update(cx, |_, cx| cx.notify()) {
                    tracing::debug!("RomM panel closed before a restore finished: {err:#}");
                }
            }) {
                tracing::debug!("removed-games dialog closed before a restore finished: {err:#}");
            }
        })
        .detach();
}

/// Open the removed-games dialog for the games currently excluded from sync.
pub(super) fn open_removed_games_dialog(
    panel: WeakEntity<RommDetailPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(emu) = crate::emulation_store(cx) else {
        return;
    };
    let rows: Vec<RestoreListRow> = emu.romm_excluded_games().iter().map(build_row).collect();
    let panel_one = panel.clone();
    let panel_all = panel;

    let spec = RestoreListDialogSpec::new(
        t("manage.romm.removed.title"),
        "romm-removed",
        Rc::new(|| RestoreListLabels {
            filter_placeholder: t("manage.romm.removed.filter_placeholder"),
            no_match: t("manage.romm.removed.no_match"),
            restore: t("manage.romm.removed.restore"),
            close: t("manage.romm.removed.close"),
            restore_all: t("manage.romm.removed.restore_all"),
        }),
        Rc::new(|count| {
            if count == 1 {
                t("manage.romm.removed.count_one")
            } else {
                t_args(
                    "manage.romm.removed.count_other",
                    &[("count", &count.to_string())],
                )
            }
        }),
        Rc::new(move |row_ids, dialog, window, cx| {
            if let Some(row_id) = row_ids.into_iter().next() {
                restore_one(row_id, dialog, panel_one.clone(), window, cx);
            }
        }),
    )
    .hint(Rc::new(|rows| {
        match rows.iter().filter(|row| row.muted_title).count() {
            0 => None,
            1 => Some(t("manage.romm.removed.unidentified_hint_one")),
            n => Some(t_args(
                "manage.romm.removed.unidentified_hint_other",
                &[("count", &n.to_string())],
            )),
        }
    }))
    .on_restore_all(Rc::new(move |_, window, cx| {
        if let Err(err) = panel_all.update(cx, |panel, cx| panel.restore_excluded(window, cx)) {
            tracing::warn!("RomM panel closed before restoring removed games: {err:#}");
        }
        window.close_dialog(cx);
    }));
    open_restore_list_dialog(spec, rows, window, cx);
}

#[cfg(test)]
mod tests {
    use irori_ui::components::matching_restore_rows;

    use super::*;

    #[test]
    fn search_matches_title_or_platform_ignoring_case() {
        let rows = [
            RestoreListRow::new("1", "Chrono Trigger", None, "SNES", false),
            RestoreListRow::new("2", "Golden Sun", None, "Game Boy Advance", false),
        ];
        assert_eq!(matching_restore_rows(&rows, ""), [0, 1]);
        assert_eq!(matching_restore_rows(&rows, "  "), [0, 1]);
        assert_eq!(matching_restore_rows(&rows, "chrono"), [0]);
        assert_eq!(matching_restore_rows(&rows, "BOY ADV"), [1]);
        assert!(matching_restore_rows(&rows, "zelda").is_empty());
    }
}
