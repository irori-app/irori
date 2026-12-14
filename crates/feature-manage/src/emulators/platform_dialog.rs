//! Focused platform modal: shows every compatible emulator and RetroArch core
//! for one console so the user can download, launch, configure, or switch the
//! default in one click.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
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
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use super::PROGRESS_TICK;
use super::configure::open_engine_settings;
use super::custom::{
    confirm_remove_custom_engine, open_custom_engine_dialog, open_custom_engine_dialog_for_system,
};
use super::open::{self, open_engine};
use super::ops::{
    EngineOps, InstallTarget, cancel_install, core_key, core_name, engine_key, engine_ops,
    start_install,
};
use super::setup::open_emulation_setup;
use super::ui::{
    bios_line, can_install_engine, cheevos_badge, choice_name, confirm_danger_dialog,
    custom_definition, dialog_scroll_height, dialog_title, dialog_width, games_label,
    install_choice, latest_update, muted_xs, neutral_pill, not_downloadable_text, render_op,
    scrollable_viewport, semantic_pill, single_install_meta, themed_system_logo,
};
use crate::common::{PILL, notify_error};
use crate::format;

struct RowCtx<'a> {
    system: &'a systems::System,
    statuses: &'a [EngineStatus],
    cur_def: Option<&'a EngineRef>,
    recommended: Option<EngineRef>,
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
    let add_sys_id = system_id.clone();
    let dialog = cx.new(|cx| PlatformDialog::new(system_id, window, cx));
    let width = dialog_width(42., window);
    window.open_dialog(cx, move |d, _, cx| {
        let header = dialog_title(
            IconName::Gamepad2,
            cx.theme().primary,
            title.clone(),
            None,
            cx,
        );
        let add_sys = add_sys_id.clone();
        let add_custom = div().flex_1().child(
            Button::new("platform-add-custom")
                .debug_selector(|| "platform-add-custom".into())
                .ghost()
                .xsmall()
                .rounded(PILL)
                .icon(IconName::Plus)
                .label(t("manage.emulators.custom.add"))
                .on_click(move |_, window, cx| {
                    let sys_id = add_sys.clone();
                    let handle = window.window_handle();
                    window.close_dialog(cx);
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            open_custom_engine_dialog_for_system(sys_id, window, cx);
                        });
                    });
                }),
        );
        let close = Button::new("platform-dialog-close")
            .outline()
            .rounded(PILL)
            .label(t("manage.emulators.close"))
            .on_click(|_, window, cx| window.close_dialog(cx));
        d.title(header)
            .width(width)
            .child(dialog.clone())
            .footer(DialogFooter::new().child(add_custom).child(close))
    });
}

pub(super) struct PlatformDialog {
    system_id: String,
    pub(super) statuses: Option<Vec<EngineStatus>>,
    bios: Option<SystemBios>,
    pub(super) releases: HashMap<String, Vec<Release>>,
    games: usize,
    ops: Entity<EngineOps>,
    seen_revision: u64,
    ticking: bool,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PlatformDialog {
    pub(super) fn new(system_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            let mut all = b.all_engine_releases(false).await;
            let mut out = Vec::new();
            for id in ids {
                if let Some(list) = all.remove(&id) {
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
        confirm_danger_dialog(
            "platform-remove-engine",
            title,
            desc,
            t("manage.emulators.remove_confirm"),
            move |window, cx| {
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
                let engine = engine.clone();
                let ver = ver.clone();
                let fp = fp.clone();
                let _ = view.update(cx, |this, cx| {
                    this.run_action(err, window, cx, async move {
                        match fp {
                            Some(app_id) => b.remove_flatpak_engine(&engine, &app_id).await,
                            None => {
                                b.remove_engine_version(&engine, &ver.unwrap_or_default())
                                    .await
                            }
                        }
                    });
                });
            },
            window,
            cx,
        );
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
                        p.push(c.license.clone());
                    }
                    p.join(" · ")
                })
                .unwrap_or_default();
        }
        if inst {
            let mut p = Vec::new();
            if let Some(meta) = single_install_meta(st) {
                p.push(meta);
            }
            if !m.license.is_empty() {
                p.push(m.license.clone());
            }
            return p.join(" · ");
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
        can_make_default: bool,
        update: Option<Release>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = &st.manifest;
        let opening = open::openable(cx).read(cx).opening.contains(&m.id);
        let view = cx.entity().downgrade();
        let (id, name, def_c) = (m.id.clone(), m.name.clone(), choice.clone());
        let st_clone = st.clone();
        let core_rm = choice.core.clone();
        let mut row = h_flex().gap_1p5().items_center();
        if let Some(rel) = update {
            let (upd_id, lbl) = (
                m.id.clone(),
                t_args("manage.emulators.update", &[("version", &rel.version)]),
            );
            row = row.child(
                Button::new(eid("platform-update", ix))
                    .debug_selector(move || format!("platform-update-{ix}"))
                    .primary()
                    .xsmall()
                    .rounded(PILL)
                    .icon(IconName::RefreshCw)
                    .label(lbl)
                    .on_click(move |_, _, cx| {
                        let target = InstallTarget::Engine {
                            id: upd_id.clone(),
                            release: Some(rel.clone()),
                            make_default: true,
                        };
                        start_install(target, cx);
                    }),
            );
        }
        if can_make_default {
            row = row.child(
                Button::new(eid("platform-default", ix))
                    .outline()
                    .xsmall()
                    .rounded(PILL)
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
                    .debug_selector(move || format!("platform-open-{ix}"))
                    .outline()
                    .xsmall()
                    .rounded(PILL)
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
                    .debug_selector(move || format!("platform-cfg-{ix}"))
                    .ghost()
                    .xsmall()
                    .compact()
                    .rounded(PILL)
                    .icon(IconName::Settings)
                    .tooltip(t("manage.emulators.configure"))
                    .accessibility_label(t("manage.emulators.configure"))
                    .on_click(move |_, w, cx| open_engine_settings(&id, w, cx)),
            );
        }
        row.child(
            Button::new(eid("platform-more", ix))
                .debug_selector(move || format!("platform-more-{ix}"))
                .ghost()
                .xsmall()
                .compact()
                .rounded(PILL)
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
        let (radius, bg, success) = {
            let t = cx.theme();
            (t.radius, t.secondary, t.success)
        };
        let hairline = hairline_color(cx);
        let is_inst = Self::choice_installed(choice, row_ctx.statuses);
        let is_def = is_inst && row_ctx.cur_def == Some(choice);
        let is_recommended = row_ctx.recommended.as_ref() == Some(choice);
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
                        .rounded(PILL)
                        .label(t("manage.emulators.cancel"))
                        .on_click(move |_, _, cx| cancel_install(&op_key, cx)),
                )
                .into_any_element()
        } else if is_inst {
            self.render_installed_actions(
                ix,
                choice,
                st,
                row_ctx.inst_total > 1 && !is_def,
                update,
                cx,
            )
        } else if can_dl {
            let (c, eng_inst) = (choice.clone(), st.is_installed());
            let sel = format!("platform-install-{}", choice.to_string().replace(':', "-"));
            Button::new(eid("platform-install", ix))
                .debug_selector(move || sel.clone())
                .map(|b| {
                    if is_recommended && !any_ready {
                        b.primary()
                    } else {
                        b.outline()
                    }
                })
                .xsmall()
                .rounded(PILL)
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
                .xsmall()
                .rounded(PILL)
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
                        .xsmall()
                        .compact()
                        .rounded(PILL)
                        .icon(IconName::ExternalLink)
                        .tooltip(t("manage.emulators.download_page"))
                        .accessibility_label(t("manage.emulators.download_page"))
                        .on_click(move |_, _, cx| cx.open_url(&url));
                    r.child(site)
                })
                .into_any_element()
        };

        let sha256_verified = choice.core.is_none()
            && (self
                .releases
                .get(&m.id)
                .and_then(|l| l.first())
                .is_some_and(|r| r.sha256.is_some() || r.checksum_url.is_some())
                || m.sources.iter().any(|s| match s {
                    irori_engines::manifest::Source::Github { checksums, .. }
                    | irori_engines::manifest::Source::Gitlab { checksums, .. }
                    | irori_engines::manifest::Source::Forgejo { checksums, .. } => {
                        checksums.is_some()
                    }
                    _ => false,
                }));
        let flags = render::RowFlags {
            ix,
            inst: is_inst,
            def: is_def,
            recommended: is_recommended,
            sha256_verified,
        };
        let title_row = render_row_tags(choice, m, flags, row_ctx, cx);
        let reason_line = is_recommended.then(|| {
            recommendation_reason_text(
                row_ctx.system.recommendation_reason_for(choice),
                &row_ctx.system.name,
            )
        });
        let fg = cx.theme().foreground;
        Some(
            h_flex()
                .id(eid("platform-launcher", ix))
                .w_full()
                .px_3()
                .py_2p5()
                .gap_3()
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(if is_inst {
                    success.opacity(0.36)
                } else {
                    hairline
                })
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(title_row)
                        .when_some(reason_line, |col, reason| {
                            col.child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .truncate()
                                    .child(reason),
                            )
                        })
                        .when(!sub.is_empty(), |col| {
                            col.child(muted_xs(sub, cx).truncate())
                        }),
                )
                .child(actions)
                .into_any_element(),
        )
    }
}

mod render;
pub(super) use render::recommendation_reason_text;
use render::{build_more_menu, render_row_tags};
