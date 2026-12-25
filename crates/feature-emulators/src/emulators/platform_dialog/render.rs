//! Rendering helpers and Render implementation for the platform emulator dialog.

use irori_engines::manifest::Source;
use irori_engines::{RecommendationReason, ReleaseChannel};

use super::*;

pub(crate) fn recommendation_reason_text(
    reason: RecommendationReason,
    system_name: &str,
) -> SharedString {
    match reason {
        RecommendationReason::Default => t_args(
            "manage.emulators.recommended.default",
            &[("system", system_name)],
        ),
        RecommendationReason::Accuracy => t_args(
            "manage.emulators.recommended.accuracy",
            &[("system", system_name)],
        ),
        RecommendationReason::Compatibility => t_args(
            "manage.emulators.recommended.compatibility",
            &[("system", system_name)],
        ),
        RecommendationReason::Performance => t_args(
            "manage.emulators.recommended.performance",
            &[("system", system_name)],
        ),
        RecommendationReason::Features => t_args(
            "manage.emulators.recommended.features",
            &[("system", system_name)],
        ),
    }
}

pub(super) struct RowFlags {
    pub(super) ix: usize,
    pub(super) inst: bool,
    pub(super) def: bool,
    pub(super) recommended: bool,
    pub(super) sha256_verified: bool,
}

fn managed_channel_for(m: &EngineManifest, host: Host) -> Option<ReleaseChannel> {
    let key = host.key();
    m.sources.iter().find_map(|s| match s {
        Source::Github {
            assets, channel, ..
        }
        | Source::Gitlab {
            assets, channel, ..
        }
        | Source::Forgejo {
            assets, channel, ..
        } if assets.contains_key(&key) => Some(*channel),
        _ => None,
    })
}

pub(super) fn render_row_tags(
    choice: &EngineRef,
    m: &EngineManifest,
    flags: RowFlags,
    row_ctx: &RowCtx<'_>,
    cx: &App,
) -> gpui_kit::Div {
    let c = UiColors::of(cx);
    let channel = choice
        .core
        .is_none()
        .then(|| managed_channel_for(m, row_ctx.host))
        .flatten();
    let tags = [
        (
            flags.def,
            t("manage.emulators.tag.default"),
            Some(c.success),
        ),
        (
            flags.recommended,
            t("manage.emulators.platform.recommended"),
            Some(c.primary),
        ),
        (
            flags.sha256_verified,
            t("manage.emulators.tag.sha256"),
            Some(c.success),
        ),
        (
            matches!(channel, Some(ReleaseChannel::Prerelease)),
            t("manage.emulators.tag.channel_prerelease"),
            Some(c.info),
        ),
        (
            matches!(channel, Some(ReleaseChannel::Rolling)),
            t("manage.emulators.tag.channel_rolling"),
            Some(c.info),
        ),
        (
            choice.core.is_none() && m.portable_layout.is_some(),
            t("manage.emulators.tag.portable"),
            None,
        ),
        (
            m.is_closed_source(),
            t("manage.emulators.tag.closed_source"),
            None,
        ),
        (
            m.installable_via_flatpak(row_ctx.host, row_ctx.has_fp) && !flags.inst,
            t("manage.emulators.tag.flathub"),
            None,
        ),
        (m.experimental, t("manage.emulators.tag.experimental"), None),
        (m.custom, t("manage.emulators.tag.custom"), None),
    ];
    let subscribed_tag = (!m.custom)
        .then(|| irori_engines::engine_origin(&m.id))
        .and_then(|o| match o {
            irori_engines::CatalogOrigin::Subscribed { name, .. } => Some(name),
            _ => None,
        });
    h_flex()
        .gap_1p5()
        .flex_wrap()
        .items_center()
        .child(title_sm(choice_name(choice)))
        .children(
            tags.into_iter()
                .filter(|t| t.0)
                .map(|(_, label, tone)| match tone {
                    Some(color) => semantic_pill(label, color, cx),
                    None => neutral_pill(label, cx),
                }),
        )
        .when_some(subscribed_tag, |r, name| r.child(neutral_pill(name, cx)))
        .when(cheevos::SUPPORTED.contains(&m.id.as_str()), |r| {
            r.child(cheevos_badge(&format!("dlg-{}-{}", flags.ix, m.id), cx))
        })
}

pub(super) fn build_more_menu(
    mut menu: PopupMenu,
    st: &EngineStatus,
    core_rm: Option<&str>,
    view: &WeakEntity<PlatformDialog>,
) -> PopupMenu {
    let m = &st.manifest;
    let single = st
        .installations
        .first()
        .filter(|_| st.installations.len() == 1);
    let folder = single.and_then(|i| {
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
        // A core from the user's own RetroArch folder stays theirs to manage.
        if st.core_removable(cid) {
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
        }
    } else {
        if let Some(prev) = st.rollback_version.clone() {
            let (v, id, nm) = (view.clone(), m.id.clone(), m.name.clone());
            menu = menu.item(
                PopupMenuItem::new(t_args(
                    "manage.emulators.catalog.rollback_to",
                    &[("version", &prev)],
                ))
                .icon(IconName::RotateCcw)
                .on_click(move |_, w, cx| {
                    let (b, id_run, nm_err) = (backend(cx), id.clone(), nm.clone());
                    let err = t_args(
                        "manage.emulators.catalog.rollback_failed",
                        &[("engine", &nm_err)],
                    );
                    if let Err(err) = v.update(cx, |this, cx| {
                        this.run_action(err, w, cx, async move {
                            b.rollback_engine(&id_run).await.map(|_| ())
                        });
                    }) {
                        tracing::debug!("platform dialog closed before rollback: {err:#}");
                    }
                }),
            );
        }
        let managed_count = st
            .installations
            .iter()
            .filter(|i| i.origin == Origin::Managed)
            .count();
        if managed_count > 0 || m.downloadable_on(Host::current()) {
            let id = m.id.clone();
            menu = menu.item(
                PopupMenuItem::new(t("manage.emulators.catalog.versions"))
                    .icon(IconName::Layers)
                    .on_click(move |_, w, cx| {
                        crate::emulators::versions_dialog::open_versions_dialog(id.clone(), w, cx)
                    }),
            );
        }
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
    if !m.custom {
        let (v, picked) = (
            view.clone(),
            EngineRef {
                engine: m.id.clone(),
                core: core_rm.map(str::to_string),
            },
        );
        menu = menu.item(
            PopupMenuItem::new(t("manage.emulators.use_program")).on_click(move |_, w, cx| {
                let _ = v.update(cx, |this, cx| this.pick_path(Some(picked.clone()), w, cx));
            }),
        );
        if st.installations.iter().any(|i| i.origin == Origin::Custom) {
            let (v, id) = (view.clone(), m.id.clone());
            menu = menu.item(
                PopupMenuItem::new(t("manage.emulators.clear_program")).on_click(
                    move |_, w, cx| {
                        let _ =
                            v.update(cx, |this, cx| this.clear_custom_program(id.clone(), w, cx));
                    },
                ),
            );
        }
    } else {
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

pub(super) struct UninstalledRowFlags {
    pub(super) can_dl: bool,
    pub(super) is_recommended: bool,
    pub(super) any_ready: bool,
}

impl PlatformDialog {
    pub(super) fn render_uninstalled_actions(
        &self,
        ix: usize,
        choice: &EngineRef,
        st: &EngineStatus,
        flags: UninstalledRowFlags,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slug = choice.to_string().replace(':', "-");
        let pick_button = || {
            let (picked, sel) = (choice.clone(), format!("platform-pick-{slug}"));
            btn(eid("platform-pick", ix), t("manage.emulators.use_program"))
                .debug_selector(move || sel.clone())
                .outline()
                .icon(IconName::FolderOpen)
                .on_click(
                    cx.listener(move |this, _, w, cx| this.pick_path(Some(picked.clone()), w, cx)),
                )
        };
        let row = h_flex().gap_1p5().flex_shrink_0().items_center();
        if flags.can_dl {
            let (c, eng_inst, any_ready, sel) = (
                choice.clone(),
                st.is_installed(),
                flags.any_ready,
                format!("platform-install-{slug}"),
            );
            let install = btn(eid("platform-install", ix), t("manage.emulators.install"))
                .debug_selector(move || sel.clone())
                .map(|b| {
                    if flags.is_recommended && !any_ready {
                        b.primary()
                    } else {
                        b.outline()
                    }
                })
                .icon(IconName::Download)
                .on_click(cx.listener(move |this, _, w, cx| {
                    install_choice(&c, eng_inst, cx);
                    if !any_ready {
                        this.set_default(c.clone(), cx);
                    }
                    this.ensure_ticker(w, cx);
                }));
            if choice.core.is_none() || !st.is_installed() {
                row.child(pick_button()).child(install).into_any_element()
            } else {
                row.child(install)
                    .child(more_menu_btn(
                        ix,
                        st.clone(),
                        choice.core.clone(),
                        cx.entity().downgrade(),
                    ))
                    .into_any_element()
            }
        } else {
            let url = st.manifest.homepage.clone();
            row.child(pick_button())
                .when(!url.is_empty(), |r| {
                    r.child(
                        icon_btn(
                            eid("platform-site", ix),
                            IconName::ExternalLink,
                            t("manage.emulators.download_page"),
                        )
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
                .into_any_element()
        }
    }
}

impl Render for PlatformDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(system) = systems::get(&self.system_id) else {
            return div().into_any_element();
        };
        let Some(statuses) = self.statuses.as_ref() else {
            return spinner_center().into_any_element();
        };
        let c = UiColors::of(cx);
        let maker_fg = legible(c.primary, &[c.secondary, c.bg], TEXT_CONTRAST, cx);

        let mut choices = irori_engines::choices_for(&self.system_id);
        for st in statuses {
            if st.manifest.custom
                && st.manifest.systems.contains(&self.system_id)
                && !choices.iter().any(|ch| ch.engine == st.manifest.id)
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
            .filter(|ch| choice_installed(ch, statuses))
            .count();
        let any_ready = inst_total > 0;
        let logo = themed_system_logo(&system.id, rems(6.6), rems(2.6), &system.short, false, cx);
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
            semantic_pill(t("manage.emulators.platform.ready"), c.success, cx)
        } else {
            neutral_pill(t("manage.emulators.systems.needs_emulator"), cx)
        };
        let sys_id = self.system_id.clone();
        let header_action = if self.games > 0 {
            btn(
                "platform-view-games",
                t("manage.emulators.platform.view_in_library"),
            )
            .debug_selector(|| "platform-view-games".into())
            .outline()
            .icon(IconName::LibraryBig)
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                irori_ui::hooks::open_emulated_library(Some(sys_id.clone()), cx);
            })
        } else {
            btn("platform-add-game", t("manage.emulators.platform.add_game"))
                .debug_selector(|| "platform-add-game".into())
                .outline()
                .icon(IconName::Plus)
                .on_click(move |_, window, cx| {
                    let sys_id = sys_id.clone();
                    close_then_open(window, cx, move |w, cx| {
                        irori_ui::hooks::open_add_emulated_game(sys_id, w, cx);
                    });
                })
        };
        let header = h_flex()
            .w_full()
            .p_3()
            .gap_3()
            .flex_wrap()
            .rounded(cx.theme().radius_lg)
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .items_center()
            .child(logo_frame(rems(7.4), rems(3.5), logo, cx).px_2())
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(10.))
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .font_bold()
                                    .text_color(maker_fg)
                                    .child(format!("{} · {}", system.maker, system.year)),
                            )
                            .child(status_tag),
                    )
                    .child(muted_xs(meta_line, cx)),
            )
            .child(div().flex_shrink_0().child(header_action));

        let (host, has_fp) = (Host::current(), irori_engines::flatpak::is_available());
        let row_ctx = RowCtx {
            system,
            statuses,
            cur_def: cur_def.as_ref(),
            recommended: system.recommended_engine_for(host, has_fp),
            inst_total,
            host,
            has_fp,
        };
        let rows: Vec<AnyElement> = choices
            .iter()
            .enumerate()
            .filter_map(|(ix, ch)| self.render_row(ix, ch, &row_ctx, cx))
            .collect();
        let (has_bios, saved_bios_dir, bios_color, bios_text) = self.bios_summary(cx);
        let footer = row_between()
            .pt_3()
            .border_t(px(1.))
            .border_color(c.hairline)
            .gap_3()
            .flex_wrap()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .flex_1()
                    .child(Icon::new(IconName::Cpu).xsmall().text_color(bios_color))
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
                    .flex_wrap()
                    .when_some(saved_bios_dir, |r, dir| {
                        r.child(
                            icon_btn(
                                "platform-open-bios",
                                IconName::ExternalLink,
                                t("manage.emulators.bios.open_folder"),
                            )
                            .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                    })
                    .when(has_bios, |r| {
                        r.child(
                            btn(
                                "platform-add-bios-file",
                                t("manage.emulators.bios.add_file"),
                            )
                            .outline()
                            .icon(IconName::File)
                            .on_click(cx.listener(|this, _, w, cx| this.pick_bios_files(w, cx))),
                        )
                        .child(
                            btn(
                                "platform-choose-bios",
                                t("manage.emulators.bios.folder_short"),
                            )
                            .outline()
                            .icon(IconName::FolderOpen)
                            .on_click(cx.listener(|this, _, w, cx| this.pick_path(None, w, cx))),
                        )
                    })
                    .child(
                        btn("platform-import-roms", t("manage.setup.open"))
                            .outline()
                            .icon(IconName::FolderPlus)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let id = this.system_id.clone();
                                close_then_open(window, cx, move |w, cx| {
                                    irori_ui::hooks::import_folder(Some(id), w, cx)
                                });
                            })),
                    )
                    .child(
                        btn("platform-find-roms", t("manage.emulators.rom_folders"))
                            .ghost()
                            .icon(IconName::FolderPlus)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                open_emulation_setup(window, cx);
                            }),
                    ),
            );

        v_flex()
            .id("platform-dialog")
            .debug_selector(|| "platform-dialog".into())
            .w_full()
            .gap_3p5()
            .child(header)
            .child(scrollable_viewport(
                "platform-launchers-viewport",
                dialog_scroll_height(26., 18., window),
                v_flex()
                    .id("platform-launchers-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .pr_2()
                    .gap_2()
                    .children(rows),
            ))
            .child(footer)
            .into_any_element()
    }
}

impl PlatformDialog {
    fn bios_location(&self, cx: &Context<Self>) -> (bool, Option<PathBuf>) {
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
        (has_bios, saved_bios_dir)
    }
}

impl PlatformDialog {
    fn bios_summary(
        &self,
        cx: &Context<Self>,
    ) -> (
        bool,
        Option<PathBuf>,
        gpui_kit::Hsla,
        gpui_kit::SharedString,
    ) {
        let c = irori_ui::theme::UiColors::of(cx);
        let bios_info = self.bios.as_ref().and_then(bios_line);
        let (has_bios, saved_bios_dir) = self.bios_location(cx);
        let bios_color = if bios_info.as_ref().is_some_and(|(w, _)| *w) {
            c.warn_fg
        } else {
            c.muted
        };
        let bios_text = bios_info
            .map(|(_, l)| l)
            .unwrap_or_else(|| t("manage.emulators.platform.bios_not_needed"));
        (has_bios, saved_bios_dir, bios_color, bios_text)
    }
}
