//! "Removed games" panel of General -> Library & stores (`RemovedGamesServiceExt`).

use std::rc::Rc;

use gpui_kit::{AnyView, App, Window};
use irori_services_backups::{self as backups, RemovedEntry, RemovedGamesServiceExt as _};
use irori_ui::components::restore_list_dialog as dlg;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

pub(crate) fn panel(cx: &mut App) -> AnyView {
    let lib = models(cx).library.clone();
    dlg::restore_summary_view(
        move |cx| cx.observe(&lib, |_, _, cx| cx.notify()),
        Rc::new(|_, cx| {
            let entries = backups::removed_entries(&models(cx).library.read(cx).user);
            let n = entries.len().to_string();
            let summary = if entries.len() == 1 {
                t("settings.removed_games.summary_one")
            } else {
                t_args("settings.removed_games.summary_other", &[("count", &n)])
            };
            dlg::restore_summary_row(
                t("settings.field.panel_removed_games.label"),
                summary,
                "removed-games-manage",
                t("settings.removed_games.manage"),
                Rc::new(move |w, cx| open_removed_games_dialog(&entries, w, cx)),
                cx,
            )
        }),
        cx,
    )
}

fn open_removed_games_dialog(entries: &[RemovedEntry], window: &mut Window, cx: &mut App) {
    let reg = backend(cx).stores_registry();
    let rows = entries
        .iter()
        .map(|e| {
            let day = irori_ui::dates::localized_day(&e.removed_at);
            let sub = (!day.is_empty())
                .then(|| t_args("settings.removed_games.removed_on", &[("date", &day)]));
            let store = backups::store_display_name(&reg, &e.id.runner);
            dlg::RestoreListRow::new(e.id.key(), e.title.clone(), sub, store, false)
        })
        .collect();
    let spec = dlg::RestoreListDialogSpec::new(
        t("settings.removed_games.title"),
        "removed-games",
        Rc::new(|| {
            dlg::RestoreListLabels::new(
                t("settings.removed_games.filter_placeholder"),
                t("settings.removed_games.no_match"),
                t("settings.removed_games.restore"),
                t("settings.removed_games.close"),
                t("settings.removed_games.restore_all"),
            )
        }),
        Rc::new(|n| {
            let s = n.to_string();
            if n == 1 {
                t("settings.removed_games.count_one")
            } else {
                t_args("settings.removed_games.count_other", &[("count", &s)])
            }
        }),
        Rc::new(|row_ids, dialog, window, cx| {
            let (b, ids) = (backend(cx), backups::parse_removed_keys(&row_ids));
            let task = irori_ui::state::run_infallible(cx, async move { b.restore_removed(&ids) });
            let msg = Rc::new(|removed: &[dlg::RestoreListRow], count: usize| {
                let s = count.to_string();
                match removed {
                    [r] => t_args(
                        "settings.removed_games.restored_one",
                        &[("title", &r.title)],
                    ),
                    _ => t_args("settings.removed_games.restored_other", &[("count", &s)]),
                }
            });
            dlg::RestoreListDialog::complete_restore_task(dialog, row_ids, task, msg, window, cx);
        }),
    )
    .badge_max_w(10.0)
    .hint(Rc::new(|_| Some(t("settings.removed_games.hint"))));
    dlg::open_restore_list_dialog(spec, rows, window, cx);
}

#[cfg(test)]
mod tests;
