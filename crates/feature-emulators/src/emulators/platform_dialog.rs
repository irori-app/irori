//! Focused platform modal: shows every compatible emulator and RetroArch core
//! for one console so the user can download, launch, configure, or switch the
//! default in one click.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task,
    WeakEntity, Window, div, px, rems,
};
use irori_engines::bios::SystemBios;
use irori_engines::releases::Release;
use irori_engines::{EngineManifest, EngineRef, Host, Origin, cheevos, systems};
use irori_services::EngineStatus;
use irori_ui::components::{ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::configure::open_engine_settings;
use super::custom::{
    confirm_remove_custom_engine, custom_definition, open_custom_engine_dialog,
    open_custom_engine_dialog_for_system,
};
use super::open::{self, open_engine};
use super::ops::{
    EngineOps, InstallTarget, cancel_install, core_key, core_name, engine_key, engine_ops,
    start_install,
};
use super::setup::open_emulation_setup;
use super::ui::{
    bios_line, btn, can_install_choice, cheevos_badge, choice_installed, choice_name, close_btn,
    close_then_open, confirm_danger_dialog, dialog_scroll_height, games_label, icon_btn,
    install_choice, latest_update, logo_frame, neutral_pill, prompt_paths, render_op,
    scrollable_viewport, semantic_pill, single_install_meta, spawn_ops_ticker, spinner_center,
    surface_row, system_name, themed_system_logo,
};
use crate::common::{PILL, muted_xs, notify_error, row_between, title_sm};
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

fn more_menu_btn(
    ix: usize,
    st: EngineStatus,
    core_rm: Option<String>,
    view: WeakEntity<PlatformDialog>,
) -> impl IntoElement {
    Button::new(eid("platform-more", ix))
        .debug_selector(move || format!("platform-more-{ix}"))
        .ghost()
        .xsmall()
        .compact()
        .rounded(PILL)
        .icon(IconName::Ellipsis)
        .accessibility_label(t("manage.emulators.more"))
        .dropdown_menu(move |menu, _, _| build_more_menu(menu, &st, core_rm.as_deref(), &view))
}

/// Open the focused launcher-picker dialog for one console/platform.
pub(crate) fn open_platform_dialog(system_id: String, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let title: SharedString = system_name(&system_id).into();
    let add_sys_id = system_id.clone();
    let dialog = cx.new(|cx| PlatformDialog::new(system_id, window, cx));
    let spec = ModalShellSpec {
        icon: Some((IconName::Gamepad2, PillTone::Primary)),
        ..ModalShellSpec::new(title, 42.)
    };
    open_modal_shell(
        spec,
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        Some(Rc::new(move |_, _| {
            let add_sys = add_sys_id.clone();
            DialogFooter::new()
                .child(
                    div().flex_1().child(
                        btn("platform-add-custom", t("manage.emulators.custom.add"))
                            .debug_selector(|| "platform-add-custom".into())
                            .ghost()
                            .icon(IconName::Plus)
                            .on_click(move |_, window, cx| {
                                let sys_id = add_sys.clone();
                                close_then_open(window, cx, move |w, cx| {
                                    open_custom_engine_dialog_for_system(sys_id, w, cx);
                                });
                            }),
                    ),
                )
                .child(close_btn(
                    "platform-dialog-close",
                    t("manage.emulators.close"),
                ))
                .into_any_element()
        })),
        window,
        cx,
    );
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
    pub(super) _load: Option<Task<()>>,
    pub(super) _releases_load: Option<Task<()>>,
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
        self._load = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                open::remember(&statuses, cx);
                this.statuses = Some(statuses);
                this.bios = bios;
                cx.notify();
            });
        }));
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
            Ok(ids
                .into_iter()
                .filter_map(|id| all.remove(&id).map(|list| (id, list)))
                .collect::<Vec<_>>())
        });
        self._releases_load = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(lists) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.releases.extend(lists);
                cx.notify();
            });
        }));
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || self.ops.read(cx).running.is_empty() {
            return;
        }
        self.ticking = true;
        self._ticker = Some(spawn_ops_ticker(self.ops.clone(), window, cx, |this| {
            this.ticking = false;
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

    /// Ask for the program of `choice`'s emulator, or for a BIOS folder when `choice` is `None`.
    pub(super) fn pick_path(
        &mut self,
        choice: Option<EngineRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_bios = choice.is_none();
        let prompt = if is_bios {
            t("manage.emulators.bios.choose")
        } else {
            t("manage.emulators.use_program")
        };
        prompt_paths(
            !is_bios,
            is_bios || cfg!(target_os = "macos"),
            false,
            prompt,
            window,
            cx,
            move |this, paths, window, cx| {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let (b, sys_id) = (backend(cx), this.system_id.clone());
                match choice {
                    Some(choice) => {
                        let had_ready = this.statuses.as_deref().is_some_and(|statuses| {
                            irori_engines::choices_for(&sys_id)
                                .iter()
                                .any(|c| choice_installed(c, statuses))
                        });
                        this.run_action(
                            t("manage.emulators.program_failed"),
                            window,
                            cx,
                            async move {
                                let promoted = b
                                    .register_program_or_adopt_portable(&choice.engine, path)
                                    .await?;
                                if promoted {
                                    let name = irori_engines::engine(&choice.engine)
                                        .map(|m| m.name.clone())
                                        .unwrap_or_else(|| choice.engine.clone());
                                    b.bus.notice(irori_core::Notice::new(
                                        irori_core::NoticeLevel::Info,
                                        t_args(
                                            "manage.emulators.portable.linked",
                                            &[("engine", &name)],
                                        )
                                        .to_string(),
                                    ));
                                }
                                if !had_ready {
                                    b.set_system_engine(&sys_id, Some(&choice));
                                }
                                Ok(())
                            },
                        )
                    }
                    None => this.run_action(
                        t("manage.emulators.folders.scan_failed"),
                        window,
                        cx,
                        async move { b.set_system_bios_folder(sys_id, path).await.map(|_| ()) },
                    ),
                }
            },
        );
    }

    pub(super) fn clear_custom_program(
        &mut self,
        engine: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        self.run_action(
            t("manage.emulators.program_failed"),
            window,
            cx,
            async move { b.set_engine_program(&engine, None).await },
        );
    }

    fn pick_bios_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sys_name = system_name(&self.system_id);
        prompt_paths(
            true,
            false,
            true,
            t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &sys_name)],
            ),
            window,
            cx,
            |this, paths, window, cx| {
                let (b, sys_id) = (backend(cx), this.system_id.clone());
                this.run_action(
                    t("manage.emulators.folders.scan_failed"),
                    window,
                    cx,
                    async move { b.import_system_bios_files(sys_id, paths).await.map(|_| ()) },
                );
            },
        );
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
                let (engine, ver, fp) = (engine.clone(), ver.clone(), fp.clone());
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
        let mut p = Vec::new();
        if let Some(cid) = choice.core.as_deref() {
            let Some(c) = m.core(cid) else {
                return String::new();
            };
            if inst {
                p.push(
                    single_install_meta(st)
                        .unwrap_or_else(|| t("manage.emulators.tag.installed").to_string()),
                );
            } else if !st.is_installed() {
                p.push(t("manage.emulators.platform.core_auto_retroarch").to_string());
                p.extend(size);
            } else {
                p.push(t("manage.emulators.platform.core_hint").to_string());
            }
            if !c.license.is_empty() {
                p.push(c.license.clone());
            }
            return p.join(" · ");
        }
        if inst {
            p.extend(single_install_meta(st));
        } else if !can_dl && !m.custom {
            return not_downloadable_text(m, host).to_string();
        } else {
            if !m.custom {
                p.push(t("manage.emulators.platform.standalone_hint").to_string());
            }
            if let Some(s) = size {
                p.push(s);
            } else if m.installable_via_flatpak(host, has_fp) {
                p.push(t("manage.emulators.tag.flathub").to_string());
            }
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
        let (id, name, def_c) = (m.id.clone(), m.name.clone(), choice.clone());
        h_flex()
            .gap_1p5()
            .items_center()
            .when_some(update, |row, rel| {
                let upd_id = m.id.clone();
                row.child(
                    btn(
                        eid("platform-update", ix),
                        t_args("manage.emulators.update", &[("version", &rel.version)]),
                    )
                    .debug_selector(move || format!("platform-update-{ix}"))
                    .primary()
                    .icon(IconName::RefreshCw)
                    .on_click(move |_, _, cx| {
                        start_install(
                            InstallTarget::Engine {
                                id: upd_id.clone(),
                                release: Some(rel.clone()),
                                make_default: true,
                            },
                            cx,
                        );
                    }),
                )
            })
            .when(can_make_default, |row| {
                row.child(
                    btn(
                        eid("platform-default", ix),
                        t("manage.emulators.make_default"),
                    )
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_default(def_c.clone(), cx);
                        cx.notify();
                    })),
                )
            })
            .when(irori_engines::open::can_open(m), |row| {
                let (id, nm) = (id.clone(), SharedString::from(name));
                row.child(
                    btn(eid("platform-open", ix), t("manage.emulators.open.button"))
                        .debug_selector(move || format!("platform-open-{ix}"))
                        .outline()
                        .icon(IconName::Play)
                        .loading(opening)
                        .on_click(move |_, w, cx| open_engine(id.clone(), nm.clone(), w, cx)),
                )
            })
            .when(!m.options.is_empty(), |row| {
                let id = id.clone();
                row.child(
                    icon_btn(
                        eid("platform-cfg", ix),
                        IconName::Settings,
                        t("manage.emulators.configure"),
                    )
                    .debug_selector(move || format!("platform-cfg-{ix}"))
                    .on_click(move |_, w, cx| open_engine_settings(&id, w, cx)),
                )
            })
            .child(more_menu_btn(
                ix,
                st.clone(),
                choice.core.clone(),
                cx.entity().downgrade(),
            ))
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
        let c = UiColors::of(cx);
        let is_inst = choice_installed(choice, row_ctx.statuses);
        let is_def = is_inst && row_ctx.cur_def == Some(choice);
        let is_recommended = row_ctx.recommended.as_ref() == Some(choice);
        let can_dl = can_install_choice(choice, st, row_ctx.host, row_ctx.has_fp);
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
                    btn(eid("platform-cancel", ix), t("manage.emulators.cancel"))
                        .ghost()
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
        } else {
            self.render_uninstalled_actions(
                ix,
                choice,
                st,
                render::UninstalledRowFlags {
                    can_dl,
                    is_recommended,
                    any_ready: row_ctx.inst_total > 0,
                },
                cx,
            )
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
        let title_row = render_row_tags(
            choice,
            m,
            render::RowFlags {
                ix,
                inst: is_inst,
                def: is_def,
                recommended: is_recommended,
                sha256_verified,
            },
            row_ctx,
            cx,
        );
        let reason_line = is_recommended.then(|| {
            recommendation_reason_text(
                row_ctx.system.recommendation_reason_for(choice),
                &row_ctx.system.name,
            )
        });
        let border = if is_inst {
            c.success.opacity(0.36)
        } else {
            c.hairline
        };
        Some(
            surface_row(eid("platform-launcher", ix), border, cx)
                .py_2p5()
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
                                    .text_color(c.fg)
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

fn not_downloadable_text(m: &EngineManifest, host: Host) -> SharedString {
    let found_elsewhere = m.sources.iter().any(|s| !s.is_managed());
    let hosts = match irori_engines::EngineUnavailable::no_build(m, host).map(|e| e.reason) {
        Some(irori_engines::Unavailable::NoBuild { hosts }) => hosts,
        _ => Vec::new(),
    };
    if found_elsewhere || hosts.is_empty() {
        return t("manage.emulators.not_downloadable");
    }
    let hosts: Vec<String> = hosts
        .iter()
        .map(|h| irori_engines::host::label(h))
        .collect();
    t_args(
        "manage.emulators.no_build",
        &[("engine", &m.name), ("hosts", &hosts.join(", "))],
    )
}

mod render;
pub(super) use render::recommendation_reason_text;
use render::{build_more_menu, render_row_tags};
