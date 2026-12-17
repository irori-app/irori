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
    let theme = cx.theme();
    let (success, primary, info) = (theme.success, theme.primary, theme.info);
    let mut row = h_flex().gap_1p5().flex_wrap().items_center().child(
        div()
            .text_sm()
            .font_semibold()
            .truncate()
            .child(choice_name(choice)),
    );
    if flags.def {
        row = row.child(semantic_pill(
            t("manage.emulators.tag.default"),
            success,
            cx,
        ));
    }
    if flags.recommended {
        row = row.child(semantic_pill(
            t("manage.emulators.platform.recommended"),
            primary,
            cx,
        ));
    }
    if flags.sha256_verified {
        row = row.child(semantic_pill(t("manage.emulators.tag.sha256"), success, cx));
    }
    if choice.core.is_none() {
        match managed_channel_for(m, row_ctx.host) {
            Some(ReleaseChannel::Prerelease) => {
                row = row.child(semantic_pill(
                    t("manage.emulators.tag.channel_prerelease"),
                    info,
                    cx,
                ));
            }
            Some(ReleaseChannel::Rolling) => {
                row = row.child(semantic_pill(
                    t("manage.emulators.tag.channel_rolling"),
                    info,
                    cx,
                ));
            }
            Some(ReleaseChannel::Stable) | None => {}
        }
        if m.portable_layout.is_some() {
            row = row.child(neutral_pill(t("manage.emulators.tag.portable"), cx));
        }
    }
    if m.is_closed_source() {
        row = row.child(neutral_pill(t("manage.emulators.tag.closed_source"), cx));
    }
    if m.installable_via_flatpak(row_ctx.host, row_ctx.has_fp) && !flags.inst {
        row = row.child(neutral_pill(t("manage.emulators.tag.flathub"), cx));
    }
    if m.experimental {
        row = row.child(neutral_pill(t("manage.emulators.tag.experimental"), cx));
    }
    if m.custom {
        row = row.child(neutral_pill(t("manage.emulators.tag.custom"), cx));
    }
    if cheevos::SUPPORTED.contains(&m.id.as_str()) {
        row = row.child(cheevos_badge(&format!("dlg-{}-{}", flags.ix, m.id), cx));
    }
    row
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
        let m = &st.manifest;
        let pick_button = || {
            let picked = choice.clone();
            let pick_sel = format!("platform-pick-{}", choice.to_string().replace(':', "-"));
            Button::new(eid("platform-pick", ix))
                .debug_selector(move || pick_sel.clone())
                .outline()
                .xsmall()
                .rounded(PILL)
                .icon(IconName::FolderOpen)
                .label(t("manage.emulators.use_program"))
                .on_click(
                    cx.listener(move |this, _, w, cx| this.pick_path(Some(picked.clone()), w, cx)),
                )
        };
        if flags.can_dl {
            let (c, eng_inst) = (choice.clone(), st.is_installed());
            let any_ready = flags.any_ready;
            let sel = format!("platform-install-{}", choice.to_string().replace(':', "-"));
            let install = Button::new(eid("platform-install", ix))
                .debug_selector(move || sel.clone())
                .map(|b| {
                    if flags.is_recommended && !any_ready {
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
                }));
            // A RetroArch core row offers Choose program… inline while RetroArch
            // itself is missing; once RetroArch exists, keep the overflow menu
            // beside Install so the user can still change or clear the program.
            if choice.core.is_none() || !st.is_installed() {
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .items_center()
                    .child(pick_button())
                    .child(install)
                    .into_any_element()
            } else {
                let view = cx.entity().downgrade();
                let st_clone = st.clone();
                let core_ref = choice.core.clone();
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .items_center()
                    .child(install)
                    .child(
                        Button::new(eid("platform-more", ix))
                            .debug_selector(move || format!("platform-more-{ix}"))
                            .ghost()
                            .xsmall()
                            .compact()
                            .rounded(PILL)
                            .icon(IconName::Ellipsis)
                            .accessibility_label(t("manage.emulators.more"))
                            .dropdown_menu(move |menu, _, _| {
                                build_more_menu(menu, &st_clone, core_ref.as_deref(), &view)
                            }),
                    )
                    .into_any_element()
            }
        } else {
            let url = m.homepage.clone();
            h_flex()
                .gap_1p5()
                .flex_shrink_0()
                .items_center()
                .child(pick_button())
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
        }
    }
}

impl Render for PlatformDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let theme = cx.theme();
        let (radius_lg, radius, bg, secondary, muted, warning, primary, success) = (
            theme.radius_lg,
            theme.radius,
            theme.background,
            theme.secondary,
            theme.muted_foreground,
            theme.warning,
            theme.primary,
            theme.success,
        );
        let hairline = hairline_color(cx);
        let maker_fg = legible(primary, &[secondary, bg], TEXT_CONTRAST, cx);
        let warn_fg = legible(warning, &[secondary, bg], TEXT_CONTRAST, cx);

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
            semantic_pill(t("manage.emulators.platform.ready"), success, cx)
        } else {
            neutral_pill(t("manage.emulators.systems.needs_emulator"), cx)
        };
        let logo_box = div()
            .w(rems(7.4))
            .h(rems(3.5))
            .px_2()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(hairline)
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
                .xsmall()
                .rounded(PILL)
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
                .xsmall()
                .rounded(PILL)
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
            .gap_3()
            .flex_wrap()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .items_center()
            .child(logo_box)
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

        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();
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
            warn_fg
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
            .border_color(hairline)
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
                            Button::new("platform-open-bios")
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(PILL)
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
                                .rounded(PILL)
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
                                .rounded(PILL)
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
                            .rounded(PILL)
                            .icon(IconName::FolderPlus)
                            .label(t("manage.emulators.rom_folders"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                open_emulation_setup(window, cx);
                            }),
                    ),
            );

        let list_max_h = dialog_scroll_height(26., 18., window);
        v_flex()
            .id("platform-dialog")
            .debug_selector(|| "platform-dialog".into())
            .w_full()
            .gap_3p5()
            .child(header)
            .child(scrollable_viewport(
                "platform-launchers-viewport",
                list_max_h,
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
