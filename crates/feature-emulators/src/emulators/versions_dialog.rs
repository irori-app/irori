//! Focused version manager modal for one emulator: switch/rollback between
//! installed managed versions, remove old builds, or install a specific
//! upstream release in one click while keeping saves, BIOS, and configs intact.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_engines::Origin;
use irori_engines::releases::Release;
use irori_services::EngineStatus;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::caption;
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use super::PROGRESS_TICK;
use super::ops::{EngineOps, InstallTarget, cancel_install, engine_key, engine_ops, start_install};
use super::ui::{
    TitledDialog, confirm_danger_dialog, dialog_scroll_height, neutral_pill, open_titled_dialog,
    render_op, scrollable_viewport, semantic_pill,
};
use crate::common::{PILL, muted_xs, notify_error, notify_success};
use crate::format;

/// Open the version/rollback manager dialog for `engine_id`.
pub(super) fn open_versions_dialog(engine_id: String, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let name = irori_engines::engine(&engine_id)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| engine_id.clone());
    let title = t_args("manage.emulators.versions.title", &[("engine", &name)]);
    let dialog = cx.new(|cx| VersionsDialog::new(engine_id, window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 34.,
            icon: IconName::Layers,
            tone: PillTone::Primary,
            title,
            tip: None,
        },
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        Some(Rc::new(|_, _| {
            let close = Button::new("versions-dialog-close")
                .outline()
                .rounded(PILL)
                .label(t("manage.emulators.close"))
                .on_click(|_, window, cx| window.close_dialog(cx));
            DialogFooter::new().child(close).into_any_element()
        })),
        window,
        cx,
    );
}

struct VersionsDialog {
    engine_id: String,
    status: Option<EngineStatus>,
    releases: Option<Vec<Release>>,
    ops: Entity<EngineOps>,
    seen_revision: u64,
    ticking: bool,
    _load: Option<Task<()>>,
    _releases_load: Option<Task<()>>,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl VersionsDialog {
    fn new(engine_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ops = engine_ops(cx);
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe_in(&ops, window, |this, ops, window, cx| {
                let rev = ops.read(cx).revision;
                if rev != this.seen_revision {
                    this.seen_revision = rev;
                    this.load(window, cx);
                }
                this.ensure_ticker(window, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load(window, cx);
            }),
        ];
        let seen_revision = ops.read(cx).revision;
        let mut this = Self {
            engine_id,
            status: None,
            releases: None,
            ops,
            seen_revision,
            ticking: false,
            _load: None,
            _releases_load: None,
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this.load_releases(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.engine_id.clone());
        let task = irori_ui::run(cx, async move {
            Ok(b.engine_statuses()
                .await
                .into_iter()
                .find(|s| s.manifest.id == id))
        });
        self._load = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(status) = task.await else {
                return;
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.status = status;
                cx.notify();
            }) {
                tracing::debug!("versions dialog closed before load: {err:#}");
            }
        }));
    }

    fn load_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.engine_id.clone());
        let task = irori_ui::run(cx, async move {
            Ok(b.engine_releases(&id, false).await.unwrap_or_default())
        });
        self._releases_load = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(list) = task.await else {
                return;
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.releases = Some(list);
                cx.notify();
            }) {
                tracing::debug!("versions dialog closed before releases load: {err:#}");
            }
        }));
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || self.ops.read(cx).running.is_empty() {
            return;
        }
        self.ticking = true;
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let Ok(running) = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.ops.read(cx).running.is_empty()
                }) else {
                    return;
                };
                if !running {
                    if let Err(err) = this.update(cx, |this, _| this.ticking = false) {
                        tracing::debug!("versions dialog closed while stopping ticker: {err:#}");
                    }
                    return;
                }
            }
        }));
    }

    fn switch_to(
        &mut self,
        engine_name: String,
        inst_id: String,
        version: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, id) = (backend(cx), self.engine_id.clone());
        let task = irori_ui::run(cx, async move { b.set_engine_default(&id, &inst_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => notify_success(
                        t_args(
                            "manage.emulators.catalog.rolled_back",
                            &[("engine", &engine_name), ("version", &version)],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => {
                        notify_error(t("manage.emulators.versions.switch_failed"), &e, window, cx)
                    }
                }
                this.load(window, cx);
            }) {
                tracing::debug!("versions dialog closed before switch finished: {err:#}");
            }
        })
        .detach();
    }

    fn confirm_remove_version(
        &mut self,
        engine_name: String,
        version: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let engine_id = self.engine_id.clone();
        let title = t_args(
            "manage.emulators.remove_title",
            &[("engine", &engine_name), ("version", &version)],
        );
        let err_title = t_args(
            "manage.emulators.remove_failed",
            &[("engine", &engine_name), ("version", &version)],
        );
        confirm_danger_dialog(
            "versions-remove",
            title,
            t("manage.emulators.remove_message"),
            t("manage.emulators.remove_confirm"),
            move |window, cx| {
                let (b, id, ver, err, view) = (
                    backend(cx),
                    engine_id.clone(),
                    version.clone(),
                    err_title.clone(),
                    view.clone(),
                );
                let task =
                    irori_ui::run(cx, async move { b.remove_engine_version(&id, &ver).await });
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        if let Err(err) = cx.update(|window, cx| {
                            if let Err(e) = res {
                                notify_error(err, &e, window, cx);
                            }
                            if let Err(view_err) = view.update(cx, |this, cx| this.load(window, cx))
                            {
                                tracing::debug!(
                                    "versions dialog closed before reload: {view_err:#}"
                                );
                            }
                        }) {
                            tracing::debug!(
                                "window closed before version removal finished: {err:#}"
                            );
                        }
                    })
                    .detach();
            },
            window,
            cx,
        );
    }
    fn render_installed_section(
        &self,
        status: &EngineStatus,
        managed: &[&irori_engines::Installation],
        active_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius, secondary, success, mono) = (
            theme.radius,
            theme.secondary,
            theme.success,
            theme.mono_font_family.clone(),
        );
        let hairline = hairline_color(cx);
        let engine_name = status.manifest.name.clone();
        let mut rows = v_flex().w_full().gap_2();
        for (ix, inst) in managed.iter().enumerate() {
            let ver = inst.version.clone().unwrap_or_else(|| "?".to_string());
            let inst_id = inst.id();
            let is_active = active_id == Some(inst_id.as_str());
            let size_text = format::size(inst.size);
            let (nm_use, nm_rm, ver_use, ver_rm) = (
                engine_name.clone(),
                engine_name.clone(),
                ver.clone(),
                ver.clone(),
            );

            let mut actions = h_flex().gap_1p5().flex_shrink_0().items_center();
            if !is_active {
                actions = actions.child(
                    Button::new(ElementId::Name(format!("ver-use-{ix}").into()))
                        .outline()
                        .xsmall()
                        .rounded(PILL)
                        .icon(IconName::RotateCcw)
                        .label(t("manage.emulators.versions.use"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_to(
                                nm_use.clone(),
                                inst_id.clone(),
                                ver_use.clone(),
                                window,
                                cx,
                            );
                        })),
                );
            }
            actions = actions.child(
                Button::new(ElementId::Name(format!("ver-rm-{ix}").into()))
                    .ghost()
                    .xsmall()
                    .compact()
                    .rounded(PILL)
                    .icon(IconName::Trash)
                    .tooltip(t("manage.emulators.remove"))
                    .accessibility_label(t("manage.emulators.remove"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_remove_version(nm_rm.clone(), ver_rm.clone(), window, cx);
                    })),
            );

            rows = rows.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(radius)
                    .bg(secondary)
                    .border_1()
                    .border_color(if is_active {
                        success.opacity(0.45)
                    } else {
                        hairline
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .font_family(mono.clone())
                                    .child(ver),
                            )
                            .when(is_active, |r| {
                                r.child(semantic_pill(
                                    t("manage.emulators.versions.active"),
                                    success,
                                    cx,
                                ))
                            })
                            .when_some(size_text, |r, sz| r.child(muted_xs(sz, cx))),
                    )
                    .child(actions),
            );
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(caption(t("manage.emulators.versions.installed"), cx))
            .child(rows)
            .into_any_element()
    }
}

impl Render for VersionsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self.status.clone() else {
            return h_flex()
                .py_8()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };

        let theme = cx.theme();
        let (radius, secondary, mono) = (
            theme.radius,
            theme.secondary,
            theme.mono_font_family.clone(),
        );
        let hairline = hairline_color(cx);
        let active_id = status.default_installation().map(|i| i.id());
        let op_key = engine_key(&status.manifest.id);
        let running_op = self.ops.read(cx).running.get(&op_key).map(|o| o.snapshot());

        let managed: Vec<_> = status
            .installations
            .iter()
            .filter(|i| i.origin == Origin::Managed)
            .collect();
        let installed_versions: std::collections::HashSet<&str> = managed
            .iter()
            .filter_map(|i| i.version.as_deref())
            .collect();

        let mut body = v_flex().w_full().gap_4();

        if let Some(live) = running_op.as_ref() {
            let cancel_key = op_key.clone();
            body = body.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .rounded(radius)
                    .bg(secondary)
                    .border_1()
                    .border_color(hairline)
                    .child(render_op(live, cx))
                    .child(
                        Button::new("versions-cancel-op")
                            .ghost()
                            .xsmall()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .on_click(move |_, _, cx| cancel_install(&cancel_key, cx)),
                    ),
            );
        }

        if !managed.is_empty() {
            body = body.child(self.render_installed_section(
                &status,
                &managed,
                active_id.as_deref(),
                cx,
            ));
        }

        let available_section: AnyElement = match &self.releases {
            None => h_flex()
                .py_4()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            Some(list) => {
                let downloadable: Vec<&Release> = list
                    .iter()
                    .filter(|r| !installed_versions.contains(r.version.as_str()))
                    .take(12)
                    .collect();
                if downloadable.is_empty() {
                    muted_xs(t("manage.emulators.versions.empty_available"), cx).into_any_element()
                } else {
                    let mut rows = v_flex().w_full().gap_1p5();
                    let busy = running_op.is_some();
                    for (ix, rel) in downloadable.into_iter().enumerate() {
                        let eng_id = status.manifest.id.clone();
                        let rel_clone = rel.clone();
                        let meta: Vec<String> = [rel.size.and_then(format::size), rel.date.clone()]
                            .into_iter()
                            .flatten()
                            .collect();
                        let has_sha = rel.sha256.is_some() || rel.checksum_url.is_some();
                        rows = rows.child(
                            h_flex()
                                .w_full()
                                .px_3()
                                .py_2()
                                .gap_3()
                                .items_center()
                                .justify_between()
                                .rounded(radius)
                                .bg(secondary)
                                .border_1()
                                .border_color(hairline)
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_2()
                                        .items_center()
                                        .flex_wrap()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .font_family(mono.clone())
                                                .child(rel.version.clone()),
                                        )
                                        .when(has_sha, |r| {
                                            r.child(neutral_pill(
                                                t("manage.emulators.tag.sha256"),
                                                cx,
                                            ))
                                        })
                                        .when(!meta.is_empty(), |r| {
                                            r.child(muted_xs(meta.join(" · "), cx))
                                        }),
                                )
                                .child(
                                    Button::new(ElementId::Name(format!("ver-inst-{ix}").into()))
                                        .outline()
                                        .xsmall()
                                        .rounded(PILL)
                                        .icon(IconName::Download)
                                        .label(t("manage.emulators.install"))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            start_install(
                                                InstallTarget::Engine {
                                                    id: eng_id.clone(),
                                                    release: Some(rel_clone.clone()),
                                                    make_default: true,
                                                },
                                                cx,
                                            );
                                            this.ensure_ticker(window, cx);
                                        })),
                                ),
                        );
                    }
                    rows.into_any_element()
                }
            }
        };

        body = body.child(
            v_flex()
                .w_full()
                .gap_2()
                .child(caption(t("manage.emulators.versions.available"), cx))
                .child(available_section),
        );

        let max_h = dialog_scroll_height(24., 16., window);
        scrollable_viewport(
            "versions-dialog-viewport",
            max_h,
            v_flex()
                .id("versions-dialog-scroll")
                .debug_selector(|| "versions-dialog".into())
                .size_full()
                .overflow_y_scrollbar()
                .pr_2()
                .child(body),
        )
        .min_w(rems(18.))
        .into_any_element()
    }
}
