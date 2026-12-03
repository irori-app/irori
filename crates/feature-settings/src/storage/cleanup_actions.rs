//! Confirmation dialogs and background cleanup execution for `StoragePanel`.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, ParentElement as _, Styled as _, Window, div};
use irori_core::util::format_bytes;
use irori_services::storage::{CleanupItem, CleanupKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::model::{
    CleanupPlan, Palette, PillTone, dialog_callout, item_label, items_text, kind_text,
};
use super::rows::cleaned_text;
use super::{LISTED_ITEMS, StoragePanel};

impl StoragePanel {
    pub(super) fn confirm(
        &mut self,
        kind: CleanupKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cleanup) = self.report.as_ref().and_then(|r| r.cleanup(kind)) else {
            return;
        };
        let items: Vec<CleanupItem> = self.selection.items(cleanup).into_iter().cloned().collect();
        if items.is_empty() {
            return;
        }
        let plan = CleanupPlan {
            title: kind_text(kind, "confirm_title"),
            intro: kind_text(kind, "confirm_description"),
            bytes: items.iter().map(|i| i.bytes).sum(),
            trash: items.iter().any(|i| i.goes_to_trash(kind)),
            reloads_library: items.iter().any(|i| i.reloads_library(kind)),
            clears_art: kind == CleanupKind::ArtCache,
            single_kind: Some(kind),
            rows: items.iter().map(|i| (item_label(i), i.bytes)).collect(),
            batch: vec![(kind, items.into_iter().map(|i| i.path).collect())],
        };
        self.open_cleanup_dialog(plan, window, cx);
    }

    pub(super) fn confirm_all_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.report.as_ref() else {
            return;
        };
        let (mut batch, mut rows, mut bytes) = (Vec::new(), Vec::new(), 0u64);
        let (mut trash, mut reloads_library, mut clears_art) = (false, false, false);
        for cleanup in &report.cleanups {
            let chosen = self.selection.items(cleanup);
            if chosen.is_empty() {
                continue;
            }
            let cat_bytes: u64 = chosen.iter().map(|i| i.bytes).sum();
            bytes += cat_bytes;
            trash |= chosen.iter().any(|i| i.goes_to_trash(cleanup.kind));
            reloads_library |= chosen.iter().any(|i| i.reloads_library(cleanup.kind));
            clears_art |= cleanup.kind == CleanupKind::ArtCache;
            rows.push((
                format!(
                    "{} ({})",
                    kind_text(cleanup.kind, "title"),
                    items_text(chosen.len(), cat_bytes)
                )
                .into(),
                cat_bytes,
            ));
            batch.push((
                cleanup.kind,
                chosen.into_iter().map(|i| i.path.clone()).collect(),
            ));
        }
        if batch.is_empty() {
            return;
        }
        self.open_cleanup_dialog(
            CleanupPlan {
                title: t_args(
                    "settings.storage.cleanup.confirm_all_title",
                    &[("size", &format_bytes(bytes))],
                ),
                intro: t("settings.storage.cleanup.confirm_all_desc"),
                rows,
                bytes,
                trash,
                reloads_library,
                clears_art,
                single_kind: None,
                batch,
            },
            window,
            cx,
        );
    }

    pub(super) fn open_cleanup_dialog(
        &mut self,
        plan: CleanupPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let p = Palette::of(cx);
            let listed = plan.rows.iter().take(LISTED_ITEMS).map(|(label, size)| {
                h_flex()
                    .gap_3()
                    .text_sm()
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(p.muted_fg)
                            .child(format_bytes(*size)),
                    )
            });
            let more = plan.rows.len().saturating_sub(LISTED_ITEMS);
            let description = v_flex()
                .gap_2()
                .child(div().child(plan.intro.clone()))
                .child(v_flex().gap_1().children(listed).when(more > 0, |v| {
                    v.child(div().text_xs().text_color(p.muted_fg).child(t_args(
                        "settings.storage.and_more",
                        &[("count", &more.to_string())],
                    )))
                }))
                .when(plan.trash, |v| {
                    v.child(
                        div()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(t("settings.storage.trash_note")),
                    )
                })
                .when(!plan.trash, |v| {
                    v.child(dialog_callout(
                        IconName::ShieldCheck,
                        t("settings.storage.cleanup.kept_intact"),
                        PillTone::Success,
                        p,
                    ))
                })
                .when(plan.reloads_library, |v| {
                    v.child(dialog_callout(
                        IconName::RefreshCw,
                        t("settings.storage.cleanup.reload_library_note"),
                        PillTone::Info,
                        p,
                    ))
                });
            let ok_key = if plan.trash {
                "settings.storage.confirm_trash"
            } else if plan.reloads_library {
                "settings.storage.cleanup.confirm_reload_ok"
            } else {
                "settings.storage.confirm_ok"
            };
            let (batch, weak) = (plan.batch.clone(), weak.clone());
            let (single_kind, clears_art, reloads_library) =
                (plan.single_kind, plan.clears_art, plan.reloads_library);
            alert
                .title(plan.title.clone())
                .description(description)
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t_args(ok_key, &[("size", &format_bytes(plan.bytes))]))
                .ok_variant(if plan.trash {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Primary
                })
                .on_ok(move |_, window, cx| {
                    let batch = batch.clone();
                    weak.update(cx, |this, cx| {
                        this.clean_batch(
                            single_kind,
                            batch,
                            clears_art,
                            reloads_library,
                            window,
                            cx,
                        )
                    })
                    .ok();
                    true
                })
        });
    }

    pub(super) fn clean_batch(
        &mut self,
        single_kind: Option<CleanupKind>,
        batch: Vec<(CleanupKind, Vec<PathBuf>)>,
        clears_art: bool,
        reloads_library: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cleaning = true;
        self.cleaning_kind = single_kind;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.clean_up_many(batch).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.cleaning = false;
                this.cleaning_kind = None;
                this.highlighted_cleanup = None;
                match result {
                    Ok(done) => {
                        if clears_art {
                            irori_ui::art::art_store(cx)
                                .update(cx, |store, cx| store.clear_memory_cache(cx));
                        }
                        if reloads_library {
                            models::refresh_library(true, cx);
                        }
                        window.push_notification(
                            Notification::success(cleaned_text(done, reloads_library)),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.storage.clean_failed")),
                        cx,
                    ),
                }
                this.load(false, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
