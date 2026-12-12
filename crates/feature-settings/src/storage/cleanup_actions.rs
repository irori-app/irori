//! Confirmation dialogs and background cleanup execution for `StoragePanel`.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div,
    rems,
};
use irori_core::util::format_bytes;
use irori_services::storage::{CleanupItem, CleanupKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::{backend, models};

use crate::widgets::CAPSULE_RADIUS;

use super::StoragePanel;
use super::model::{
    CleanupPlan, Palette, PillTone, count_items_text, dialog_callout, item_label,
    kind_confirm_description, kind_confirm_title, kind_title,
};
use super::rows::cleaned_text;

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
            title: kind_confirm_title(kind),
            intro: kind_confirm_description(kind),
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
                    kind_title(cleanup.kind),
                    count_items_text(chosen.len())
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
        let rem = window.rem_size();
        let width = (rem * 32.).min((visible_size(window).width - rem * 4.).max(rem * 20.));
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = Palette::of(cx);
            let tone = if plan.trash { p.danger } else { p.primary };
            let icon = if plan.trash {
                IconName::Trash
            } else {
                IconName::BrushCleaning
            };
            let title_el = h_flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(rems(1.9))
                        .rounded_full()
                        .bg(tone.opacity(0.14))
                        .border_1()
                        .border_color(tone.opacity(0.35))
                        .child(Icon::new(icon).small().text_color(tone)),
                )
                .child(plan.title.clone());
            let listed = plan.rows.iter().enumerate().map(|(ix, (label, size))| {
                h_flex()
                    .w_full()
                    .gap_3()
                    .py_1()
                    .when(ix > 0, |r| r.border_t_1().border_color(p.border))
                    .text_sm()
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(format_bytes(*size)),
                    )
            });
            let items_box = div()
                .id("storage-confirm-items-scroll")
                .w_full()
                .max_h(rems(14.))
                .overflow_y_scrollbar()
                .px_3()
                .py_1p5()
                .rounded(p.radius)
                .bg(p.bg)
                .border_1()
                .border_color(p.border)
                .child(v_flex().w_full().children(listed));
            let ok_label = if plan.trash {
                t_args(
                    "settings.storage.confirm_trash",
                    &[("size", &format_bytes(plan.bytes))],
                )
            } else if plan.reloads_library {
                t_args(
                    "settings.storage.cleanup.confirm_reload_ok",
                    &[("size", &format_bytes(plan.bytes))],
                )
            } else {
                t_args(
                    "settings.storage.confirm_ok",
                    &[("size", &format_bytes(plan.bytes))],
                )
            };
            let (batch, weak) = (plan.batch.clone(), weak.clone());
            let (single_kind, clears_art, reloads_library) =
                (plan.single_kind, plan.clears_art, plan.reloads_library);
            let confirm_btn = Button::new("storage-cleanup-dialog-confirm")
                .rounded(CAPSULE_RADIUS)
                .icon(icon)
                .label(ok_label)
                .when(plan.trash, |b| b.danger())
                .when(!plan.trash, |b| b.primary())
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let batch = batch.clone();
                    let weak = weak.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.clean_batch(
                                single_kind,
                                batch,
                                clears_art,
                                reloads_library,
                                window,
                                cx,
                            )
                        });
                    });
                });
            dialog.title(title_el).w(width).child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.muted_fg)
                            .child(plan.intro.clone()),
                    )
                    .child(items_box)
                    .when(plan.trash, |v| {
                        v.child(dialog_callout(
                            IconName::TriangleAlert,
                            t("settings.storage.trash_note"),
                            PillTone::Warning,
                            p,
                        ))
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
                    })
                    .child(
                        DialogFooter::new()
                            .child(
                                Button::new("storage-cleanup-dialog-cancel")
                                    .ghost()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(confirm_btn),
                    )
                    .into_any_element(),
            )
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
