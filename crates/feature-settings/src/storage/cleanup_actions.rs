//! Confirmation dialogs and background cleanup execution for `StoragePanel`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, Window, div, rems};
use irori_core::util::format_bytes;
use irori_services_prefixes::{
    PrefixServiceExt as _,
    storage::{CleanupItem, CleanupKind},
};
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, ModalShellSpec, PillTone, close_modal_button, modal_footer, open_modal_shell,
    status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::{backend, models};

use super::StoragePanel;
use super::model::{CleanupPlan, count_items_text, item_label, kind_meta};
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
        let meta = kind_meta(kind);
        self.open_cleanup_dialog(
            CleanupPlan {
                title: meta.confirm_title,
                intro: meta.confirm_description,
                bytes: items.iter().map(|i| i.bytes).sum(),
                trash: items.iter().any(|i| i.goes_to_trash(kind)),
                deletes: items.iter().any(|i| !i.goes_to_trash(kind)),
                reloads_library: items.iter().any(|i| i.reloads_library(kind)),
                clears_art: kind == CleanupKind::ArtCache,
                single_kind: Some(kind),
                rows: items.iter().map(|i| (item_label(i), i.bytes)).collect(),
                batch: vec![(kind, items.into_iter().map(|i| i.path).collect())],
            },
            window,
            cx,
        );
    }

    pub(super) fn confirm_all_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.report.as_ref() else {
            return;
        };
        let (mut batch, mut rows, mut bytes) = (Vec::new(), Vec::new(), 0u64);
        let (mut trash, mut deletes) = (false, false);
        let (mut reloads_library, mut clears_art) = (false, false);
        for cleanup in &report.cleanups {
            let chosen = self.selection.items(cleanup);
            if chosen.is_empty() {
                continue;
            }
            let cat_bytes: u64 = chosen.iter().map(|i| i.bytes).sum();
            bytes += cat_bytes;
            trash |= chosen.iter().any(|i| i.goes_to_trash(cleanup.kind));
            deletes |= chosen.iter().any(|i| !i.goes_to_trash(cleanup.kind));
            reloads_library |= chosen.iter().any(|i| i.reloads_library(cleanup.kind));
            clears_art |= cleanup.kind == CleanupKind::ArtCache;
            rows.push((
                format!(
                    "{} ({})",
                    kind_meta(cleanup.kind).title,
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
                title: if trash {
                    t("settings.storage.review_selection")
                } else {
                    t_args(
                        "settings.storage.cleanup.confirm_all_title",
                        &[("size", &format_bytes(bytes))],
                    )
                },
                intro: if trash && deletes {
                    t("settings.storage.trash_selection")
                } else if trash {
                    t_args(
                        "settings.storage.confirm_trash",
                        &[("size", &format_bytes(bytes))],
                    )
                } else {
                    t("settings.storage.cleanup.confirm_all_desc")
                },
                rows,
                bytes,
                trash,
                deletes,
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
        let icon = if plan.trash {
            IconName::Trash
        } else {
            IconName::BrushCleaning
        };
        let tone = if plan.trash {
            PillTone::Danger
        } else {
            PillTone::Primary
        };
        let spec = ModalShellSpec {
            icon: Some((icon, tone)),
            ..ModalShellSpec::new(plan.title.clone(), 32.0)
        };
        let plan = Rc::new(plan);
        let body_plan = Rc::clone(&plan);
        let body = Rc::new(move |_: &mut Window, cx: &mut gpui_kit::App| {
            let c = UiColors::of(cx);
            let listed = body_plan
                .rows
                .iter()
                .enumerate()
                .map(|(ix, (label, size))| {
                    h_flex()
                        .w_full()
                        .gap_3()
                        .py_1()
                        .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                        .text_sm()
                        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(format_bytes(*size)),
                        )
                });
            let items_box = max_h_scroll(
                "storage-confirm-items-scroll",
                rems(14.),
                v_flex().w_full().px_3().py_1p5().children(listed),
            )
            .rounded(cx.theme().radius)
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline);
            let note_banner = if body_plan.trash {
                status_banner(
                    "storage-trash-note".into(),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    t("settings.storage.trash_note"),
                    None,
                    cx,
                )
            } else {
                status_banner(
                    "storage-kept-note".into(),
                    IconName::ShieldCheck,
                    PillTone::Success,
                    t("settings.storage.cleanup.kept_intact"),
                    None,
                    cx,
                )
            };
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(body_plan.intro.clone()),
                )
                .child(items_box)
                .child(note_banner)
                .when(body_plan.reloads_library, |v| {
                    v.child(status_banner(
                        "storage-reload-note".into(),
                        IconName::RefreshCw,
                        PillTone::Info,
                        t("settings.storage.cleanup.reload_library_note"),
                        None,
                        cx,
                    ))
                })
                .into_any_element()
        });
        let footer = Rc::new(move |_: &mut Window, cx: &mut gpui_kit::App| {
            let size_s = format_bytes(plan.bytes);
            let ok_label = if plan.trash && plan.deletes {
                t_args(
                    "settings.storage.cleanup.clean_selected",
                    &[("size", &size_s)],
                )
            } else if plan.trash {
                t_args("settings.storage.confirm_trash", &[("size", &size_s)])
            } else if plan.reloads_library {
                t_args(
                    "settings.storage.cleanup.confirm_reload_ok",
                    &[("size", &size_s)],
                )
            } else {
                t_args("settings.storage.confirm_ok", &[("size", &size_s)])
            };
            let mut confirm_btn = if plan.trash {
                CapsuleBtn::danger("storage-cleanup-dialog-confirm", ok_label)
            } else {
                CapsuleBtn::primary("storage-cleanup-dialog-confirm", ok_label)
            };
            confirm_btn.size = Size::Medium;
            confirm_btn.icon = Some(icon);
            let (batch, weak) = (plan.batch.clone(), weak.clone());
            let (single_kind, clears_art, reloads_library) =
                (plan.single_kind, plan.clears_art, plan.reloads_library);
            confirm_btn.on_click = Some(Box::new(move |_, window, cx| {
                window.close_dialog(cx);
                let (batch, weak) = (batch.clone(), weak.clone());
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
            }));
            modal_footer(
                None,
                vec![
                    close_modal_button(
                        "storage-cleanup-dialog-cancel",
                        t("settings.common.cancel"),
                    ),
                    confirm_btn.into_any_element(),
                ],
                cx,
            )
        });
        open_modal_shell(spec, body, Some(footer), window, cx);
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
