//! Obtainium-style JSON catalogs dialog: sync the official remote catalog,
//! subscribe/toggle/remove HTTPS JSON catalog feeds, and import/export local
//! catalog JSON files without ever allowing external catalogs to hijack
//! official emulator IDs.

mod review;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, rems,
};
use irori_engines::catalog_sources::{CatalogOrigin, CatalogSubscription, ConflictPolicy};
use irori_ui::backend;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, caption, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use super::custom::capsule_text_input;
use super::ui::{
    TitledDialog, dialog_scroll_height, neutral_pill, open_titled_dialog, scrollable_viewport,
};
use super::validation::FieldError;
use crate::common::{PILL, muted_xs, notify_error, notify_success, plain_tooltip};

/// Open the JSON catalogs manager dialog.
pub(super) fn open_catalogs_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| CatalogsDialog::new(window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 36.,
            icon: IconName::Globe,
            tone: PillTone::Primary,
            title: t("manage.emulators.catalogs.title"),
            tip: Some(("catalogs-info-tip", t("manage.emulators.catalogs.info"))),
        },
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

fn log_closed<T>(res: anyhow::Result<T>) {
    if let Err(err) = res {
        tracing::debug!("catalogs dialog closed before task completed: {err:#}");
    }
}

struct CatalogsDialog {
    subscriptions: Vec<CatalogSubscription>,
    official_count: usize,
    review: Option<review::CatalogReview>,
    import_error: Option<FieldError>,
    name_input: Entity<InputState>,
    url_input: Entity<InputState>,
    syncing: bool,
    busy: bool,
    _load: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl CatalogsDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.emulators.catalogs.name_placeholder"))
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.emulators.catalogs.url_placeholder"))
        });
        let repaint = |cx: &mut Context<Self>, input: &Entity<InputState>| {
            cx.subscribe(input, |_, _, ev, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            })
        };
        let subs = vec![repaint(cx, &name_input), repaint(cx, &url_input)];
        let official_count = irori_engines::engines()
            .iter()
            .filter(|m| irori_engines::engine_origin(&m.id) == CatalogOrigin::Official)
            .count();
        let mut this = Self {
            subscriptions: Vec::new(),
            official_count,
            review: None,
            import_error: None,
            name_input,
            url_input,
            syncing: false,
            busy: false,
            _load: None,
            _subs: subs,
        };
        this.reload(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { Ok(b.engine_catalog_subscriptions().await) },
        );
        self._load = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(list) = task.await else {
                return;
            };
            log_closed(this.update(cx, |this, cx| {
                this.subscriptions = list;
                this.official_count = irori_engines::engines()
                    .iter()
                    .filter(|m| irori_engines::engine_origin(&m.id) == CatalogOrigin::Official)
                    .count();
                cx.notify();
            }));
        }));
    }

    fn sync_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        self.syncing = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.sync_engine_catalogs(true).await) });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(err) = task.await {
                tracing::debug!("catalog sync task failed: {err:#}");
            }
            log_closed(this.update_in(cx, |this, window, cx| {
                this.syncing = false;
                notify_success(t("manage.emulators.catalogs.synced"), window, cx);
                this.reload(window, cx);
            }));
        })
        .detach();
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        let url = self.url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            return;
        }
        let display_name = if name.is_empty() {
            irori_ui::web_url_display(&url).unwrap_or_else(|| url.clone())
        } else {
            name
        };
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let sub_name = display_name.clone();
        let task = irori_ui::run(cx, async move {
            b.add_engine_catalog_subscription(sub_name, url).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match res {
                    Ok(sub) => {
                        this.name_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        this.url_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        notify_success(
                            t_args("manage.emulators.catalogs.added", &[("name", &sub.name)]),
                            window,
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.catalogs.add_failed"), &e, window, cx);
                        cx.notify();
                    }
                }
            }));
        })
        .detach();
    }

    fn toggle_sub(
        &mut self,
        id: String,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.toggle_engine_catalog_subscription(&id, enabled).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(t("manage.emulators.catalogs.toggle_failed"), &e, window, cx);
                }
                this.reload(window, cx);
            }));
        })
        .detach();
    }

    fn remove_sub(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.remove_engine_catalog_subscription(&id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(t("manage.emulators.catalogs.remove_failed"), &e, window, cx);
                }
                this.reload(window, cx);
            }));
        })
        .detach();
    }

    fn import_failed(&mut self, error: &anyhow::Error, window: &mut Window, cx: &mut App) {
        self.import_error = FieldError::from_error(error);
        if self.import_error.is_none() {
            notify_error(
                t("manage.emulators.catalogs.import_failed"),
                error,
                window,
                cx,
            );
        }
    }

    fn import_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.review.is_some() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("manage.emulators.catalogs.import_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let Ok(Some(task)) = this.update(cx, |dialog, cx| {
                if dialog.busy || dialog.review.is_some() {
                    return None;
                }
                dialog.import_error = None;
                dialog.busy = true;
                cx.notify();
                Some(irori_ui::run(cx, async move {
                    irori_engines::catalog_sources::review_import(path).await
                }))
            }) else {
                return;
            };
            let result = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((raw, entries)) => {
                        this.review = Some(review::CatalogReview::new(name, raw, entries));
                    }
                    Err(e) => this.import_failed(&e, window, cx),
                }
                cx.notify();
            }));
        })
        .detach();
    }

    fn confirm_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.as_mut() else {
            return;
        };
        if self.busy || review.available == 0 {
            return;
        }
        self.busy = true;
        cx.notify();
        let raw = std::mem::take(&mut review.raw);
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.import_engine_catalog_file(
                irori_engines::catalog_sources::CatalogInput::Reviewed(raw),
                ConflictPolicy::Skip,
            )
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            log_closed(this.update_in(cx, |this, window, cx| {
                this.busy = false;
                this.review = None;
                match res {
                    Ok(report) => {
                        let count = report.imported.len();
                        let skipped = report.skipped_official.len() + report.skipped_existing.len();
                        let msg = if skipped == 0 {
                            t_args(
                                "manage.emulators.catalogs.imported",
                                &[("count", &count.to_string())],
                            )
                        } else {
                            t_args(
                                "manage.emulators.catalogs.imported_skipped",
                                &[
                                    ("count", &count.to_string()),
                                    ("skipped", &skipped.to_string()),
                                ],
                            )
                        };
                        notify_success(msg, window, cx);
                        this.reload(window, cx);
                    }
                    Err(e) => this.import_failed(&e, window, cx),
                }
                cx.notify();
            }));
        })
        .detach();
    }

    fn export_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = irori_core::Paths::get().data.clone();
        let rx = cx.prompt_for_new_path(&start, Some("irori-emulators-catalog.json"));
        let b = backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let Ok(task) = this.update(cx, |_, cx| {
                irori_ui::run(cx, async move {
                    b.export_engine_catalog_file(dest, false).await
                })
            }) else {
                return;
            };
            let res = task.await;
            log_closed(this.update_in(cx, |_, window, cx| match res {
                Ok(()) => notify_success(t("manage.emulators.catalogs.exported"), window, cx),
                Err(e) => {
                    notify_error(t("manage.emulators.catalogs.export_failed"), &e, window, cx);
                }
            }));
        })
        .detach();
    }

    fn render_subscriptions(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if self.subscriptions.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (radius_lg, secondary, warning, bg) = (
            theme.radius_lg,
            theme.secondary,
            theme.warning,
            theme.background,
        );
        let hairline = hairline_color(cx);
        let warn_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);
        let mut list = v_flex()
            .w_full()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .overflow_hidden();
        for (ix, sub) in self.subscriptions.iter().enumerate() {
            let id_toggle = sub.id.clone();
            let id_rm = sub.id.clone();
            let display_url =
                irori_ui::web_url_display(&sub.url).unwrap_or_else(|| sub.url.clone());
            let err_tip: Option<SharedString> = sub.last_error.clone().map(Into::into);
            list = list.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .gap_2p5()
                    .items_center()
                    .justify_between()
                    .when(ix > 0, |r| r.border_t_1().border_color(hairline))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .truncate()
                                            .child(sub.name.clone()),
                                    )
                                    .when(sub.engine_count > 0, |r| {
                                        r.child(neutral_pill(sub.engine_count.to_string(), cx))
                                    })
                                    .when_some(err_tip, |r, tip| {
                                        r.child(
                                            div()
                                                .id(ElementId::Name(format!("sub-err-{ix}").into()))
                                                .tooltip(move |w, cx| {
                                                    plain_tooltip(tip.clone(), w, cx)
                                                })
                                                .child(
                                                    Icon::new(IconName::TriangleAlert)
                                                        .xsmall()
                                                        .text_color(warn_fg),
                                                ),
                                        )
                                    }),
                            )
                            .child(muted_xs(display_url, cx).truncate()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .items_center()
                            .child(
                                Switch::new(ElementId::Name(format!("cat-sub-sw-{ix}").into()))
                                    .small()
                                    .checked(sub.enabled)
                                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                                        this.toggle_sub(id_toggle.clone(), *on, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("cat-sub-rm-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .rounded(PILL)
                                    .icon(IconName::Trash)
                                    .accessibility_label(t("manage.emulators.remove"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.remove_sub(id_rm.clone(), window, cx);
                                    })),
                            ),
                    ),
            );
        }
        Some(list.into_any_element())
    }
}

impl Render for CatalogsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(review) = &self.review {
            return review.render(self.busy, window, cx);
        }
        let theme = cx.theme();
        let (radius_lg, secondary, primary) = (theme.radius_lg, theme.secondary, theme.primary);
        let hairline = hairline_color(cx);
        let can_add = !self.url_input.read(cx).value().trim().is_empty() && !self.busy;

        let official_card = h_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(icon_halo(IconName::ShieldCheck, primary, rems(1.65), cx))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.emulators.catalogs.official")),
                    )
                    .child(neutral_pill(self.official_count.to_string(), cx)),
            )
            .child(
                Button::new("catalogs-sync-official")
                    .outline()
                    .xsmall()
                    .rounded(PILL)
                    .icon(IconName::RefreshCw)
                    .label(t("manage.emulators.catalogs.sync"))
                    .loading(self.syncing)
                    .on_click(cx.listener(|this, _, window, cx| this.sync_now(window, cx))),
            );

        let subs_list = self.render_subscriptions(cx);

        let subscribe_form = v_flex()
            .w_full()
            .gap_2()
            .child(caption(t("manage.emulators.catalogs.subscribe"), cx))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(div().w(rems(9.5)).child(capsule_text_input(
                        &self.name_input,
                        self.busy,
                        window,
                        cx,
                    )))
                    .child(div().flex_1().min_w_0().child(capsule_text_input(
                        &self.url_input,
                        self.busy,
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("catalogs-subscribe-add")
                            .primary()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::Plus)
                            .label(t("manage.emulators.catalog.add_button"))
                            .loading(self.busy)
                            .disabled(!can_add)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.subscribe(window, cx);
                            })),
                    ),
            );

        let max_h = dialog_scroll_height(
            22.,
            if self.import_error.is_some() {
                20.
            } else {
                16.
            },
            window,
        );
        let body = scrollable_viewport(
            "catalogs-dialog-viewport",
            max_h,
            v_flex()
                .id("catalogs-dialog-scroll")
                .debug_selector(|| "catalogs-dialog".into())
                .size_full()
                .overflow_y_scrollbar()
                .pr_1()
                .gap_3p5()
                .child(official_card)
                .when_some(subs_list, |col, list| col.child(list))
                .child(subscribe_form),
        );

        v_flex()
            .w_full()
            .gap_3p5()
            .child(body)
            .children(self.import_error.as_ref().map(|error| error.render(cx)))
            .child(
                DialogFooter::new()
                    .child(
                        h_flex()
                            .flex_1()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Button::new("catalogs-import-json")
                                    .debug_selector(|| "catalogs-import-json".into())
                                    .disabled(self.busy)
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .icon(IconName::Import)
                                    .label(t("manage.emulators.catalogs.import"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_json(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("catalogs-export-json")
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .icon(IconName::Upload)
                                    .label(t("manage.emulators.catalogs.export"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.export_json(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("catalogs-close")
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.emulators.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
