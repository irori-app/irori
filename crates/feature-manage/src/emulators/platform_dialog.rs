//! Focused platform modal: shows every compatible emulator and RetroArch core
//! for one console so the user can download, launch, configure, or switch the
//! default in one click.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Task, WeakEntity, Window, div, px, rems,
};
use irori_engines::bios::SystemBios;
use irori_engines::releases::Release;
use irori_engines::{EngineManifest, EngineRef, Host, Origin, cheevos, systems};
use irori_services::EngineStatus;
use irori_ui::components::SystemLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::configure::open_engine_settings;
use super::custom::{confirm_remove_custom_engine, open_custom_engine_dialog};
use super::found::open_rom_sources_dialog;
use super::open::{self, open_engine};
use super::ops::{EngineOps, cancel_install, core_key, core_name, engine_key, engine_ops};
use super::{
    InstallTarget, PROGRESS_TICK, bios_line, can_install_engine, cheevos_badge, choice_name,
    custom_definition, games_label, install_choice, latest_update, muted_xs, not_downloadable_text,
    render_op, single_install_meta, start_install, system_monogram,
};
use crate::common::notify_error;
use crate::format;

struct RowCtx<'a> {
    statuses: &'a [EngineStatus],
    cur_def: Option<&'a EngineRef>,
    inst_total: usize,
    host: Host,
    has_fp: bool,
}

fn eid(prefix: &str, ix: usize) -> ElementId {
    ElementId::Name(format!("{prefix}-{ix}").into())
}

/// Open the focused launcher-picker dialog for one console/platform.
pub(crate) fn open_platform_dialog(system_id: String, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let title = systems::get(&system_id)
        .map(|s| SharedString::from(s.name.clone()))
        .unwrap_or_else(|| SharedString::from(system_id.clone()));
    let dialog = cx.new(|cx| PlatformDialog::new(system_id, window, cx));
    let width =
        (window.rem_size() * 44.).min(window.viewport_size().width - window.rem_size() * 4.);
    window.open_dialog(cx, move |d, _, _| {
        let close = Button::new("platform-dialog-close")
            .outline()
            .label(t("manage.emulators.close"))
            .on_click(|_, window, cx| window.close_dialog(cx));
        d.title(title.clone())
            .width(width)
            .child(dialog.clone())
            .footer(DialogFooter::new().child(close))
    });
}

struct PlatformDialog {
    system_id: String,
    statuses: Option<Vec<EngineStatus>>,
    bios: Option<SystemBios>,
    releases: HashMap<String, Vec<Release>>,
    games: usize,
    ops: Entity<EngineOps>,
    seen_revision: u64,
    ticking: bool,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PlatformDialog {
    fn new(system_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ops = engine_ops(cx);
        let (settings, library, openable) = (
            models(cx).settings.clone(),
            models(cx).library.clone(),
            open::openable(cx),
        );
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
            cx.observe_in(&settings, window, |this, _, w, cx| this.load(w, cx)),
            cx.observe(&library, |this, _, cx| {
                this.games = backend(cx)
                    .emulated_counts()
                    .get(&this.system_id)
                    .copied()
                    .unwrap_or(0);
                cx.notify();
            }),
            cx.observe(&openable, |_, _, cx| cx.notify()),
        ];
        let seen_revision = ops.read(cx).revision;
        let mut this = Self {
            system_id,
            statuses: None,
            bios: None,
            releases: HashMap::new(),
            games: 0,
            ops,
            seen_revision,
            ticking: false,
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this.load_releases(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, sys_id) = (backend(cx), self.system_id.clone());
        self.games = b.emulated_counts().get(&sys_id).copied().unwrap_or(0);
        let task = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let bios = b
                .bios_statuses()
                .await
                .into_iter()
                .find(|s| s.system == sys_id);
            Ok((statuses, bios))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                open::remember(&statuses, cx);
                this.statuses = Some(statuses);
                this.bios = bios;
                cx.notify();
            });
        })
        .detach();
    }

    fn load_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = Host::current();
        let mut ids: Vec<String> = irori_engines::choices_for(&self.system_id)
            .into_iter()
            .map(|c| c.engine)
            .collect();
        ids.sort();
        ids.dedup();
        ids.retain(|id| irori_engines::engine(id).is_some_and(|m| m.downloadable_on(host)));
        if ids.is_empty() {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut out = Vec::new();
            for id in ids {
                if let Ok(list) = b.engine_releases(&id, false).await {
                    out.push((id, list));
                }
            }
            Ok(out)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(lists) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                for (id, list) in lists {
                    this.releases.insert(id, list);
                }
                cx.notify();
            });
        })
        .detach();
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
                    let _ = this.update(cx, |this, _| this.ticking = false);
                    return;
                }
            }
        }));
    }

    fn run_action(
        &mut self,
        err_title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    ) {
        let task = irori_ui::run(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(err_title.clone(), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn pick_path(&mut self, engine: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let is_bios = engine.is_none();
        let prompt = if is_bios {
            "manage.emulators.bios.choose"
        } else {
            "manage.emulators.use_program"
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !is_bios,
            directories: is_bios || cfg!(target_os = "macos"),
            multiple: false,
            prompt: Some(t(prompt)),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                match engine.clone() {
                    Some(id) => this.run_action(
                        t("manage.emulators.program_failed"),
                        window,
                        cx,
                        async move {
                            b.set_engine_program(&id, Some(path)).await?;
                            b.set_engine_default(&id, "custom").await
                        },
                    ),
                    None => {
                        let sys_id = this.system_id.clone();
                        this.run_action(
                            t("manage.emulators.folders.scan_failed"),
                            window,
                            cx,
                            async move { b.set_system_bios_folder(sys_id, path).await.map(|_| ()) },
                        )
                    }
                }
            });
        })
        .detach();
    }

    fn pick_bios_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sys_name = systems::get(&self.system_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| self.system_id.clone());
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &sys_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                let sys_id = this.system_id.clone();
                this.run_action(
                    t("manage.emulators.folders.scan_failed"),
                    window,
                    cx,
                    async move { b.import_system_bios_files(sys_id, paths).await.map(|_| ()) },
                );
            });
        })
        .detach();
    }

    fn set_default(&self, choice: EngineRef, cx: &App) {
        let (b, id) = (backend(cx), self.system_id.clone());
        drop(
            b.clone()
                .spawn_blocking(move || b.set_system_engine(&id, Some(&choice))),
        );
    }

    fn confirm_remove(
        &mut self,
        engine: String,
        name: String,
        ver: Option<String>,
        fp: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let (title, desc) = if fp.is_some() {
            (
                t_args(
                    "manage.emulators.remove_flatpak_title",
                    &[("engine", &name)],
                ),
                t("manage.emulators.remove_flatpak_message"),
            )
        } else {
            let v = ver.as_deref().unwrap_or("");
            (
                t_args(
                    "manage.emulators.remove_title",
                    &[("engine", &name), ("version", v)],
                ),
                t("manage.emulators.remove_message"),
            )
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (view, engine, name, ver, fp) = (
                view.clone(),
                engine.clone(),
                name.clone(),
                ver.clone(),
                fp.clone(),
            );
            alert
                .confirm()
                .title(title.clone())
                .description(desc.clone())
                .ok_text(t("manage.emulators.remove_confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (handle, view, engine, name, ver, fp) = (
                        window.window_handle(),
                        view.clone(),
                        engine.clone(),
                        name.clone(),
                        ver.clone(),
                        fp.clone(),
                    );
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let b = backend(cx);
                            let vl = if fp.is_some() {
                                "Flathub".into()
                            } else {
                                ver.clone().unwrap_or_default()
                            };
                            let err = t_args(
                                "manage.emulators.remove_failed",
                                &[("engine", &name), ("version", &vl)],
                            );
                            let _ = view.update(cx, |this, cx| {
                                this.run_action(err, window, cx, async move {
                                    match fp {
                                        Some(app_id) => {
                                            b.remove_flatpak_engine(&engine, &app_id).await
                                        }
                                        None => {
                                            b.remove_engine_version(
                                                &engine,
                                                &ver.unwrap_or_default(),
                                            )
                                            .await
                                        }
                                    }
                                });
                            });
                        });
                    });
                    true
                })
        });
    }

    fn choice_installed(choice: &EngineRef, statuses: &[EngineStatus]) -> bool {
        statuses
            .iter()
            .find(|s| s.manifest.id == choice.engine)
            .is_some_and(|st| {
                st.is_installed() && choice.core.as_deref().is_none_or(|c| st.has_core(c))
            })
    }

    fn subtitle(&self, choice: &EngineRef, st: &EngineStatus, inst: bool, can_dl: bool) -> String {
        let (m, host, has_fp) = (
            &st.manifest,
            Host::current(),
            irori_engines::flatpak::is_available(),
        );
        let size = self
            .releases
            .get(&m.id)
            .and_then(|l| l.first())
            .and_then(|r| r.size)
            .and_then(format::size);
        if let Some(cid) = choice.core.as_deref() {
            return m
                .core(cid)
                .map(|c| {
                    let mut p = Vec::new();
                    if inst {
                        p.push(t("manage.emulators.tag.installed").to_string());
                    } else if !st.is_installed() {
                        p.push(t("manage.emulators.platform.core_auto_retroarch").to_string());
                        if let Some(s) = size {
                            p.push(s);
                        }
                    } else {
                        p.push(t("manage.emulators.platform.core_hint").to_string());
                    }
                    if !c.license.is_empty() {
                        p.push(
                            t_args("manage.emulators.license", &[("license", &c.license)])
                                .to_string(),
                        );
                    }
                    p.join(" · ")
                })
                .unwrap_or_default();
        }
        if inst {
            return single_install_meta(st).unwrap_or_else(|| m.license.clone());
        }
        if !can_dl && !m.custom {
            return not_downloadable_text(m, host).to_string();
        }
        let mut p = Vec::new();
        if !m.custom {
            p.push(t("manage.emulators.platform.standalone_hint").to_string());
        }
        if let Some(s) = size {
            p.push(s);
        } else if m.installable_via_flatpak(host, has_fp) {
            p.push(t("manage.emulators.tag.flathub").to_string());
        }
        if !m.license.is_empty() {
            p.push(m.license.clone());
        }
        p.join(" · ")
    }

    fn render_installed_actions(
        &self,
        ix: usize,
        choice: &EngineRef,
        st: &EngineStatus,
        is_def: bool,
        inst_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = &st.manifest;
        let opening = open::openable(cx).read(cx).opening.contains(&m.id);
        let view = cx.entity().downgrade();
        let (id, name, def_c) = (m.id.clone(), m.name.clone(), choice.clone());
        let st_clone = st.clone();
        let core_rm = choice.core.clone();
        let mut row = h_flex().gap_1p5().items_center();
        if inst_total > 1 && !is_def {
            row = row.child(
                Button::new(eid("platform-default", ix))
                    .outline()
                    .small()
                    .label(t("manage.emulators.make_default"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_default(def_c.clone(), cx);
                        cx.notify();
                    })),
            );
        }
        if irori_engines::open::can_open(m) {
            let (id, nm) = (id.clone(), SharedString::from(name.clone()));
            row = row.child(
                Button::new(eid("platform-open", ix))
                    .secondary()
                    .small()
                    .icon(IconName::Play)
                    .label(t("manage.emulators.open.button"))
                    .loading(opening)
                    .on_click(move |_, w, cx| open_engine(id.clone(), nm.clone(), w, cx)),
            );
        }
        if !m.options.is_empty() {
            let id = id.clone();
            row = row.child(
                Button::new(eid("platform-cfg", ix))
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip(t("manage.emulators.configure"))
                    .accessibility_label(t("manage.emulators.configure"))
                    .on_click(move |_, w, cx| open_engine_settings(&id, w, cx)),
            );
        }
        row.child(
            Button::new(eid("platform-more", ix))
                .ghost()
                .small()
                .compact()
                .icon(IconName::Ellipsis)
                .accessibility_label(t("manage.emulators.more"))
                .dropdown_menu(move |menu, _, _| {
                    build_more_menu(menu, &st_clone, core_rm.as_deref(), &view)
                }),
        )
        .into_any_element()
    }

    fn render_row(
        &self,
        ix: usize,
        choice: &EngineRef,
        row_ctx: &RowCtx<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let st = row_ctx
            .statuses
            .iter()
            .find(|s| s.manifest.id == choice.engine)?;
        let m = &st.manifest;
        let (border, radius, bg, success) = {
            let t = cx.theme();
            (t.border, t.radius, t.secondary, t.success)
        };
        let is_inst = Self::choice_installed(choice, row_ctx.statuses);
        let is_def = is_inst && row_ctx.cur_def == Some(choice);
        let any_ready = row_ctx.inst_total > 0;
        let can_dl = can_install_engine(m, row_ctx.host, row_ctx.has_fp)
            || (choice.core.is_some() && st.is_installed());
        let update = choice
            .core
            .is_none()
            .then(|| latest_update(&self.releases, st))
            .flatten();
        let op_key = choice
            .core
            .as_deref()
            .map(core_key)
            .filter(|k| self.ops.read(cx).running.contains_key(k))
            .unwrap_or_else(|| engine_key(&m.id));
        let op = self.ops.read(cx).running.get(&op_key).map(|o| o.snapshot());
        let sub = self.subtitle(choice, st, is_inst, can_dl);

        let actions: AnyElement = if let Some(live) = op {
            h_flex()
                .gap_2()
                .items_center()
                .child(render_op(&live, cx))
                .child(
                    Button::new(eid("platform-cancel", ix))
                        .ghost()
                        .xsmall()
                        .label(t("manage.emulators.cancel"))
                        .on_click(move |_, _, cx| cancel_install(&op_key, cx)),
                )
                .into_any_element()
        } else if let Some(rel) = update {
            let (id, lbl) = (
                m.id.clone(),
                t_args("manage.emulators.update", &[("version", &rel.version)]),
            );
            Button::new(eid("platform-update", ix))
                .primary()
                .small()
                .icon(IconName::RefreshCw)
                .label(lbl)
                .on_click(move |_, _, cx| {
                    let target = InstallTarget::Engine {
                        id: id.clone(),
                        release: Some(rel.clone()),
                        make_default: true,
                    };
                    start_install(target, cx);
                })
                .into_any_element()
        } else if is_inst {
            self.render_installed_actions(ix, choice, st, is_def, row_ctx.inst_total, cx)
        } else if can_dl {
            let (c, eng_inst) = (choice.clone(), st.is_installed());
            let sel = format!("platform-install-{}", choice.to_string().replace(':', "-"));
            Button::new(eid("platform-install", ix))
                .debug_selector(move || sel.clone())
                .map(|b| {
                    if ix == 0 && !any_ready {
                        b.primary()
                    } else {
                        b.outline()
                    }
                })
                .small()
                .icon(IconName::Download)
                .label(t("manage.emulators.install"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    install_choice(&c, eng_inst, cx);
                    if !any_ready {
                        this.set_default(c.clone(), cx);
                    }
                    this.ensure_ticker(w, cx);
                }))
                .into_any_element()
        } else {
            let (id, url) = (m.id.clone(), m.homepage.clone());
            let pick = Button::new(eid("platform-pick", ix))
                .outline()
                .small()
                .icon(IconName::FolderOpen)
                .label(t("manage.emulators.use_program"))
                .on_click(
                    cx.listener(move |this, _, w, cx| this.pick_path(Some(id.clone()), w, cx)),
                );
            h_flex()
                .gap_1p5()
                .items_center()
                .child(pick)
                .when(!url.is_empty(), |r| {
                    let site = Button::new(eid("platform-site", ix))
                        .ghost()
                        .small()
                        .icon(IconName::ExternalLink)
                        .tooltip(t("manage.emulators.download_page"))
                        .accessibility_label(t("manage.emulators.download_page"))
                        .on_click(move |_, _, cx| cx.open_url(&url));
                    r.child(site)
                })
                .into_any_element()
        };

        let title_row = render_row_tags(ix, choice, m, is_inst, is_def, row_ctx, cx);
        Some(
            h_flex()
                .id(eid("platform-launcher", ix))
                .w_full()
                .p_3()
                .gap_3()
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(if is_inst {
                    success.opacity(0.4)
                } else {
                    border
                })
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(title_row)
                        .when(!sub.is_empty(), |col| {
                            col.child(muted_xs(sub, cx).truncate())
                        }),
                )
                .child(actions)
                .into_any_element(),
        )
    }
}

fn render_row_tags(
    ix: usize,
    choice: &EngineRef,
    m: &EngineManifest,
    is_inst: bool,
    is_def: bool,
    row_ctx: &RowCtx<'_>,
    cx: &App,
) -> gpui_kit::Div {
    let mut row = h_flex().gap_1p5().flex_wrap().items_center().child(
        div()
            .text_sm()
            .font_semibold()
            .truncate()
            .child(choice_name(choice)),
    );
    if is_def {
        row = row.child(
            Tag::success()
                .xsmall()
                .child(t("manage.emulators.tag.default")),
        );
    }
    if ix == 0 && !is_inst {
        row = row.child(
            Tag::primary()
                .xsmall()
                .child(t("manage.emulators.platform.recommended")),
        );
    }
    if m.installable_via_flatpak(row_ctx.host, row_ctx.has_fp) && !is_inst {
        row = row.child(
            Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.tag.flathub")),
        );
    }
    if m.experimental {
        row = row.child(
            Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.tag.experimental")),
        );
    }
    if m.custom {
        row = row.child(
            Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.tag.custom")),
        );
    }
    if cheevos::SUPPORTED.contains(&m.id.as_str()) {
        row = row.child(cheevos_badge(&format!("dlg-{ix}-{}", m.id), cx));
    }
    row
}

fn build_more_menu(
    mut menu: PopupMenu,
    st: &EngineStatus,
    core_rm: Option<&str>,
    view: &WeakEntity<PlatformDialog>,
) -> PopupMenu {
    let m = &st.manifest;
    let single = (st.installations.len() == 1).then(|| &st.installations[0]);
    let folder: Option<PathBuf> = single.and_then(|i| {
        i.dir
            .clone()
            .or_else(|| (i.origin != Origin::Flatpak).then(|| i.program.clone()))
    });
    if let Some(f) = folder {
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.open_folder"))
                .on_click(move |_, _, cx| cx.reveal_path(&f)),
        );
    }
    if let Some(cid) = core_rm {
        let (v, cid) = (view.clone(), cid.to_string());
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.core.remove")).on_click(move |_, w, cx| {
                let (b, cn, c) = (backend(cx), core_name(&cid), cid.clone());
                let err = t_args("manage.emulators.core.remove_failed", &[("core", &cn)]);
                let _ = v.update(cx, |this, cx| {
                    this.run_action(err, w, cx, async move { b.remove_core(&c).await })
                });
            }),
        );
    } else {
        let ver = single
            .filter(|i| i.origin == Origin::Managed)
            .and_then(|i| i.version.clone());
        let fp = st.managed_flatpak.clone();
        if ver.is_some() || fp.is_some() {
            let (v, id, nm) = (view.clone(), m.id.clone(), m.name.clone());
            menu = menu.item(PopupMenuItem::new(t("manage.emulators.remove")).on_click(
                move |_, w, cx| {
                    let _ = v.update(cx, |this, cx| {
                        this.confirm_remove(id.clone(), nm.clone(), ver.clone(), fp.clone(), w, cx)
                    });
                },
            ));
        }
    }
    if m.custom {
        let (ex, id, nm) = (custom_definition(st), m.id.clone(), m.name.clone());
        menu = menu
            .item(
                PopupMenuItem::new(t("manage.emulators.custom.edit"))
                    .on_click(move |_, w, cx| open_custom_engine_dialog(Some(ex.clone()), w, cx)),
            )
            .item(
                PopupMenuItem::new(t("manage.emulators.custom.remove")).on_click(
                    move |_, w, cx| confirm_remove_custom_engine(id.clone(), nm.clone(), w, cx),
                ),
            );
    }
    if !m.homepage.is_empty() {
        let u = m.homepage.clone();
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.homepage"))
                .on_click(move |_, _, cx| cx.open_url(&u)),
        );
    }
    menu
}

impl Render for PlatformDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(system) = systems::get(&self.system_id) else {
            return div().into_any_element();
        };
        let Some(statuses) = self.statuses.as_ref() else {
            return h_flex()
                .py_8()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };
        let (border, radius, bg, secondary, muted, warning, primary) = {
            let t = cx.theme();
            (
                t.border,
                t.radius,
                t.background,
                t.secondary,
                t.muted_foreground,
                t.warning,
                t.primary,
            )
        };
        let mut choices = irori_engines::choices_for(&self.system_id);
        for st in statuses {
            if st.manifest.custom
                && st.manifest.systems.contains(&self.system_id)
                && !choices.iter().any(|c| c.engine == st.manifest.id)
            {
                choices.push(EngineRef {
                    engine: st.manifest.id.clone(),
                    core: None,
                });
            }
        }
        let cur_def = backend(cx).system_engine(&self.system_id, statuses);
        let inst_total = choices
            .iter()
            .filter(|c| Self::choice_installed(c, statuses))
            .count();
        let any_ready = inst_total > 0;
        let logo = SystemLogo::of(&system.id, rems(7.5), rems(3.0))
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| system_monogram(&system.short, false, cx).into_any_element());
        let launchers = if choices.len() == 1 {
            t("manage.emulators.platform.launchers_one")
        } else {
            t_args(
                "manage.emulators.platform.launchers_other",
                &[("count", &choices.len().to_string())],
            )
        };
        let meta_line = if self.games > 0 {
            format!("{launchers} · {}", games_label(self.games))
        } else {
            launchers.to_string()
        };
        let status_tag = if any_ready {
            Tag::success()
                .xsmall()
                .child(t("manage.emulators.platform.ready"))
        } else {
            Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.systems.needs_emulator"))
        };
        let logo_box = div()
            .w(rems(8.5))
            .h(rems(4.0))
            .px_2()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(logo);
        let header_action = if self.games > 0 {
            let sys_id = self.system_id.clone();
            Button::new("platform-view-games")
                .debug_selector(|| "platform-view-games".into())
                .outline()
                .small()
                .icon(IconName::LibraryBig)
                .label(t("manage.emulators.platform.view_in_library"))
                .on_click(move |_, window, cx| {
                    let sys_id = sys_id.clone();
                    window.close_dialog(cx);
                    irori_ui::hooks::open_emulated_library(Some(sys_id), cx);
                })
        } else {
            let sys_id = self.system_id.clone();
            Button::new("platform-add-game")
                .debug_selector(|| "platform-add-game".into())
                .outline()
                .small()
                .icon(IconName::Plus)
                .label(t("manage.emulators.platform.add_game"))
                .on_click(move |_, window, cx| {
                    let sys_id = sys_id.clone();
                    let handle = window.window_handle();
                    window.close_dialog(cx);
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            irori_ui::hooks::open_add_emulated_game(sys_id, window, cx);
                        });
                    });
                })
        };
        let header = h_flex()
            .w_full()
            .p_3()
            .gap_4()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .items_center()
            .child(logo_box)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary)
                                    .child(format!("{} · {}", system.maker, system.year)),
                            )
                            .child(status_tag),
                    )
                    .child(muted_xs(meta_line, cx)),
            )
            .child(div().flex_shrink_0().child(header_action));

        let row_ctx = RowCtx {
            statuses,
            cur_def: cur_def.as_ref(),
            inst_total,
            host: Host::current(),
            has_fp: irori_engines::flatpak::is_available(),
        };
        let rows: Vec<AnyElement> = choices
            .iter()
            .enumerate()
            .filter_map(|(ix, c)| self.render_row(ix, c, &row_ctx, cx))
            .collect();
        let bios_info = self.bios.as_ref().and_then(bios_line);
        let has_bios = self.bios.as_ref().is_some_and(|b| !b.files.is_empty());
        let saved_bios_dir: Option<PathBuf> = has_bios
            .then(|| {
                let app = backend(cx).settings.app();
                app.system_bios_folders
                    .get(&self.system_id)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| (!app.bios_folder.trim().is_empty()).then_some(&app.bios_folder))
                    .map(PathBuf::from)
            })
            .flatten();
        let bios_color = if bios_info.as_ref().is_some_and(|(w, _)| *w) {
            warning
        } else {
            muted
        };
        let bios_text = bios_info
            .map(|(_, l)| l)
            .unwrap_or_else(|| t("manage.emulators.platform.bios_not_needed"));
        let footer = h_flex()
            .w_full()
            .pt_3()
            .border_t(px(1.))
            .border_color(border)
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .flex_1()
                    .child(Icon::new(IconName::Cpu).xsmall().text_color(muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .text_color(bios_color)
                            .child(bios_text),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when_some(saved_bios_dir, |r, dir| {
                        r.child(
                            Button::new("platform-open-bios")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("manage.emulators.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                    })
                    .when(has_bios, |r| {
                        r.child(
                            Button::new("platform-add-bios-file")
                                .outline()
                                .xsmall()
                                .icon(IconName::File)
                                .label(t("manage.emulators.bios.add_file"))
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.pick_bios_files(w, cx)),
                                ),
                        )
                        .child(
                            Button::new("platform-choose-bios")
                                .outline()
                                .xsmall()
                                .icon(IconName::FolderOpen)
                                .label(t("manage.emulators.bios.folder_short"))
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.pick_path(None, w, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("platform-find-roms")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderSearch)
                            .label(t("manage.emulators.systems.find_roms"))
                            .on_click(|_, w, cx| open_rom_sources_dialog(w, cx)),
                    ),
            );

        v_flex()
            .id("platform-dialog")
            .debug_selector(|| "platform-dialog".into())
            .w_full()
            .gap_4()
            .child(header)
            .child(
                v_flex()
                    .id("platform-launchers-scroll")
                    .max_h(rems(26.))
                    .overflow_y_scrollbar()
                    .gap_2()
                    .children(rows),
            )
            .child(footer)
            .into_any_element()
    }
}
