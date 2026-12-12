//! Rendering helpers and Render implementation for the platform emulator dialog.

use irori_engines::RecommendationReason;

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
}

pub(super) fn render_row_tags(
    choice: &EngineRef,
    m: &EngineManifest,
    flags: RowFlags,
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
    if flags.def {
        row = row.child(
            Tag::success()
                .xsmall()
                .child(t("manage.emulators.tag.default")),
        );
    }
    if flags.recommended {
        row = row.child(
            Tag::primary()
                .xsmall()
                .child(t("manage.emulators.platform.recommended")),
        );
    }
    if m.is_closed_source() {
        row = row.child(
            Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.tag.closed_source")),
        );
    }
    if m.installable_via_flatpak(row_ctx.host, row_ctx.has_fp) && !flags.inst {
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
