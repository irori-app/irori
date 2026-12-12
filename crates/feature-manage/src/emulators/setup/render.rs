//! Rendering for the single-screen emulation setup guide.

use super::*;

impl Render for SetupGuide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = irori_ui::surface::hairline_color(cx);
        let radius = theme.radius;
        let radius_lg = theme.radius_lg;
        let bg = theme.background;
        let secondary = theme.secondary;
        let warning = theme.warning;
        let success = theme.success;
        let info = theme.info;

        if self.language.changed() {
            self.folder_selects.clear();
        }
        let app = models(cx).settings.read(cx).app.clone();
        let folders = app.rom_folders.clone();
        let report = crate::emulation_store(cx)
            .map(|s| s.scan_report())
            .unwrap_or_default();
        let folder_rows_data = folders::collect_folder_rows(&app, &report);
        let folder_rows = self.render_folder_rows(&folder_rows_data, window, cx);
        let counts = self.counts(cx);
        let games: usize = counts.values().sum();
        let choices = self.choices(cx);
        let missing_count = choices
            .iter()
            .filter(|(_, _, c, ready)| c.is_some() && !*ready)
            .count();
        let any_installing = !self.ops.read(cx).running.is_empty();
        let found_add: Vec<PathBuf> = self.found.as_ref().map(found_paths).unwrap_or_default();
        let found_systems = self.found.as_ref().map_or(0, |f| f.add.len());
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();

        let bios_rows: Vec<AnyElement> = counts
            .keys()
            .filter_map(|system| {
                let status = self.bios.get(system)?;
                let (warn, text) = bios_line(status)?;
                let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
                let saved = app
                    .system_bios_folders
                    .get(system)
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .or_else(|| {
                        (!app.bios_folder.trim().is_empty()).then(|| app.bios_folder.clone())
                    });
                let open_dir = saved.as_deref().map(PathBuf::from);
                let is_ready = status.state == SystemState::Ready;
                let file_sys_id = system.clone();
                let file_sys_name = name.clone();
                let sys_id = system.clone();
                let sys_name = name.clone();
                let subtitle: SharedString = if is_ready {
                    saved
                        .map(SharedString::from)
                        .unwrap_or_else(|| t("manage.emulators.bios.ready"))
                } else if saved.is_none() {
                    format!("{text} · {}", t("manage.emulators.bios.not_chosen")).into()
                } else {
                    text
                };
                Some(
                    h_flex()
                        .id(ElementId::Name(format!("setup-bios-{system}").into()))
                        .gap_2()
                        .py_2()
                        .px_3()
                        .items_center()
                        .justify_between()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().text_xs().font_semibold().child(name))
                                        .when(is_ready, |r| {
                                            r.child(
                                                Tag::success()
                                                    .xsmall()
                                                    .child(t("manage.emulators.bios.ready")),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if warn { warning } else { muted })
                                        .truncate()
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .items_center()
                                .when_some(open_dir, |r, dir| {
                                    r.child(
                                        Button::new(ElementId::Name(
                                            format!("setup-bios-open-{system}").into(),
                                        ))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .rounded(PILL)
                                        .icon(IconName::ExternalLink)
                                        .tooltip(t("manage.emulators.bios.open_folder"))
                                        .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                                    )
                                })
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("setup-bios-file-{system}").into(),
                                    ))
                                    .outline()
                                    .xsmall()
                                    .rounded(PILL)
                                    .icon(IconName::File)
                                    .label(t("manage.emulators.bios.add_file"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pick_system_bios_files(
                                                file_sys_id.clone(),
                                                file_sys_name.clone(),
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("setup-bios-pick-{system}").into(),
                                    ))
                                    .outline()
                                    .xsmall()
                                    .rounded(PILL)
                                    .icon(IconName::FolderOpen)
                                    .label(if is_ready {
                                        t("manage.emulators.bios.change_folder")
                                    } else {
                                        t("manage.emulators.bios.folder_short")
                                    })
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pick_system_bios(
                                                sys_id.clone(),
                                                sys_name.clone(),
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        let rem = window.rem_size();
        let max_body_h = (visible_size(window).height - rem * 15.).max(rem * 12.);

        let emulators_section = (!choices.is_empty()).then(|| {
            let rows: Vec<AnyElement> = choices
                .iter()
                .map(|(system, count, choice, ready)| {
                    let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
                    let progress = self.choice_progress(choice.as_ref(), cx);
                    let row_install: Option<(EngineRef, bool)> = (!*ready && progress.is_none())
                        .then(|| {
                            let c = choice.as_ref()?;
                            let st = self
                                .statuses
                                .as_ref()?
                                .iter()
                                .find(|s| s.manifest.id == c.engine)?;
                            let can_dl = can_install_engine(&st.manifest, host, has_fp)
                                || (c.core.is_some() && st.is_installed());
                            can_dl.then(|| (c.clone(), st.is_installed()))
                        })
                        .flatten();
                    let state: AnyElement = if let Some(pct) = progress {
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(Spinner::new().xsmall())
                            .when_some(pct, |r, p| {
                                r.child(div().text_xs().text_color(muted).child(t_args(
                                    "manage.emulators.progress.percent",
                                    &[("percent", &format!("{p:.0}"))],
                                )))
                            })
                            .into_any_element()
                    } else if *ready {
                        Tag::success()
                            .xsmall()
                            .child(t("manage.emulators.system.ready"))
                            .into_any_element()
                    } else if let Some((c, eng_inst)) = row_install {
                        Button::new(ElementId::Name(format!("setup-install-{system}").into()))
                            .outline()
                            .xsmall()
                            .rounded(PILL)
                            .icon(IconName::Download)
                            .label(t("manage.emulators.install"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                install_choice(&c, eng_inst, cx);
                                this.ensure_ticker(window, cx);
                            }))
                            .into_any_element()
                    } else {
                        Tag::secondary()
                            .xsmall()
                            .child(t("manage.setup.emulators.to_install"))
                            .into_any_element()
                    };
                    let engine = choice.as_ref().map(choice_name).unwrap_or_default();
                    let closed_source = choice
                        .as_ref()
                        .and_then(|c| irori_engines::engine(&c.engine))
                        .is_some_and(|m| m.is_closed_source());
                    let meta = if *count == 1 {
                        t_args("manage.setup.emulators.row_one", &[("engine", &engine)])
                    } else {
                        t_args(
                            "manage.setup.emulators.row_other",
                            &[("count", &count.to_string()), ("engine", &engine)],
                        )
                    };
                    h_flex()
                        .id(ElementId::Name(format!("setup-{system}").into()))
                        .gap_3()
                        .py_2()
                        .px_3()
                        .items_center()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .flex_wrap()
                                        .items_center()
                                        .child(div().text_sm().font_medium().truncate().child(name))
                                        .when(closed_source, |r| {
                                            r.child(
                                                Tag::secondary()
                                                    .xsmall()
                                                    .child(t("manage.emulators.tag.closed_source")),
                                            )
                                        }),
                                )
                                .child(div().text_xs().text_color(muted).truncate().child(meta)),
                        )
                        .child(state)
                        .into_any_element()
                })
                .collect();
            let mut list = v_flex()
                .rounded(radius)
                .border_1()
                .border_color(hairline)
                .bg(secondary)
                .overflow_hidden();
            for (idx, row) in rows.into_iter().enumerate() {
                if idx > 0 {
                    list = list.child(irori_ui::surface::hairline(cx));
                }
                list = list.child(row);
            }
            v_flex()
                .gap_2()
                .pt_2p5()
                .border_t_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("manage.setup.emulators.heading")),
                        )
                        .child(info_tip(
                            "setup-emulators-tip",
                            t("manage.setup.emulators.intro"),
                            cx,
                        )),
                )
                .child(list)
        });

        let matching_detected_bios: Option<DetectedBiosFolder> = self
            .detected_bios
            .iter()
            .find(|det| {
                counts.keys().any(|sys_id| {
                    det.systems.contains(sys_id)
                        && self
                            .bios
                            .get(sys_id)
                            .is_some_and(|b| b.state != SystemState::Ready)
                })
            })
            .cloned();

        let bios_section = (!bios_rows.is_empty()).then(|| {
            let mut list = v_flex()
                .rounded(radius)
                .border_1()
                .border_color(hairline)
                .bg(secondary)
                .overflow_hidden();
            for (idx, row) in bios_rows.into_iter().enumerate() {
                if idx > 0 {
                    list = list.child(irori_ui::surface::hairline(cx));
                }
                list = list.child(row);
            }
            v_flex()
                .gap_2()
                .pt_2p5()
                .border_t_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("manage.emulators.bios.dialog_title")),
                        )
                        .child(info_tip(
                            "setup-bios-tip",
                            t("manage.emulators.bios.description"),
                            cx,
                        )),
                )
                .when_some(matching_detected_bios, |col, det| {
                    let sys_names: Vec<String> = det
                        .systems
                        .iter()
                        .take(3)
                        .map(|id| {
                            systems::get(id)
                                .map(|s| s.short.clone())
                                .unwrap_or_else(|| id.clone())
                        })
                        .collect();
                    let label = t_args(
                        "manage.emulators.bios.detected_found",
                        &[("source", &det.label), ("systems", &sys_names.join(", "))],
                    );
                    col.child(
                        h_flex()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded(radius)
                            .bg(info.opacity(0.1))
                            .border_1()
                            .border_color(info.opacity(0.35))
                            .items_center()
                            .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                            .child(div().flex_1().min_w_0().text_xs().truncate().child(label))
                            .child(
                                Button::new("setup-use-detected-bios")
                                    .primary()
                                    .xsmall()
                                    .rounded(PILL)
                                    .label(t("manage.emulators.bios.use_detected"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_detected_bios(det.clone(), window, cx)
                                    })),
                            ),
                    )
                })
                .child(list)
        });

        let add_folder_primary = games == 0 && found_add.is_empty();
        let is_empty_state =
            folder_rows.is_empty() && found_add.is_empty() && choices.is_empty() && !self.scanning;

        let folders_body: AnyElement = if is_empty_state {
            v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .py_6()
                .px_5()
                .rounded(radius_lg)
                .border_1()
                .border_color(hairline)
                .bg(secondary)
                .child(
                    div()
                        .size_10()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(hairline)
                        .child(Icon::new(IconName::Joystick).small().text_color(muted)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .text_center()
                        .child(t("manage.setup.folders.intro")),
                )
                .child(
                    Button::new("setup-add-folder")
                        .debug_selector(|| "setup-add-folder".into())
                        .small()
                        .primary()
                        .rounded(PILL)
                        .icon(IconName::FolderPlus)
                        .label(t("manage.emulators.folders.add"))
                        .disabled(self.scanning)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.pick_rom_folders(window, cx)),
                        ),
                )
                .into_any_element()
        } else {
            let mut folders_list = v_flex()
                .w_full()
                .rounded(radius)
                .border_1()
                .border_color(hairline)
                .bg(secondary)
                .overflow_hidden();
            let has_folders = !folder_rows.is_empty();
            for (idx, row) in folder_rows.into_iter().enumerate() {
                if idx > 0 {
                    folders_list = folders_list.child(irori_ui::surface::hairline(cx));
                }
                folders_list = folders_list.child(row);
            }
            v_flex()
                .gap_3()
                .when(!found_add.is_empty(), |d| {
                    let paths = found_add.clone();
                    d.child(
                        h_flex()
                            .gap_3()
                            .p_3()
                            .rounded(radius)
                            .bg(info.opacity(0.1))
                            .border_1()
                            .border_color(info.opacity(0.35))
                            .items_center()
                            .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                            .child(div().flex_1().min_w_0().text_xs().child(
                                if found_systems == 1 {
                                    t("manage.rom_sources.found_one")
                                } else {
                                    t_args(
                                        "manage.rom_sources.found_other",
                                        &[("count", &found_systems.to_string())],
                                    )
                                },
                            ))
                            .child(
                                Button::new("setup-add-found")
                                    .debug_selector(|| "setup-add-found".into())
                                    .small()
                                    .primary()
                                    .rounded(PILL)
                                    .label(t("manage.setup.folders.add_found"))
                                    .disabled(self.scanning)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.add_folders(paths.clone(), window, cx);
                                    })),
                            ),
                    )
                })
                .when(has_folders, |d| d.child(folders_list))
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .flex_wrap()
                        .child(
                            Button::new("setup-add-folder")
                                .debug_selector(|| "setup-add-folder".into())
                                .small()
                                .rounded(PILL)
                                .map(|b| {
                                    if add_folder_primary {
                                        b.primary()
                                    } else {
                                        b.outline()
                                    }
                                })
                                .icon(IconName::FolderPlus)
                                .label(t("manage.emulators.folders.add"))
                                .disabled(self.scanning)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_rom_folders(window, cx)
                                })),
                        )
                        .when(self.scanning || !folders.is_empty(), |row| {
                            row.child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .text_xs()
                                    .text_color(if games > 0 && !self.scanning {
                                        success
                                    } else {
                                        muted
                                    })
                                    .when(self.scanning, |d| d.child(Spinner::new().xsmall()))
                                    .child(if self.scanning {
                                        t("manage.emulators.folders.scanning")
                                    } else if games == 0 {
                                        t("manage.emulators.folders.none_found")
                                    } else if games == 1 {
                                        t("manage.emulators.folders.found_one")
                                    } else {
                                        t_args(
                                            "manage.emulators.folders.found",
                                            &[
                                                ("games", &games.to_string()),
                                                ("systems", &counts.len().to_string()),
                                            ],
                                        )
                                    }),
                            )
                        }),
                )
                .into_any_element()
        };

        v_flex()
            .id("emulation-setup-dialog")
            .debug_selector(|| "emulation-setup-dialog".into())
            .gap_3p5()
            .child(
                v_flex().w_full().max_h(max_body_h).child(
                    v_flex().flex_1().w_full().overflow_hidden().child(
                        div().flex_1().w_full().overflow_hidden().child(
                            v_flex()
                                .id("emulation-setup-scroll")
                                .size_full()
                                .overflow_y_scrollbar()
                                .gap_3()
                                .child(folders_body)
                                .children(emulators_section)
                                .children(bios_section),
                        ),
                    ),
                ),
            )
            .child(
                h_flex()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(hairline)
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.setup.files_stay")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("setup-close")
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .label(t("manage.emulators.close"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .when(games > 0 && missing_count > 0 && !any_installing, |d| {
                                d.child(
                                    Button::new("setup-install-all")
                                        .debug_selector(|| "setup-install-all".into())
                                        .primary()
                                        .small()
                                        .rounded(PILL)
                                        .icon(IconName::Download)
                                        .label(if missing_count == 1 {
                                            t("manage.setup.emulators.install_one")
                                        } else {
                                            t_args(
                                                "manage.setup.emulators.install_other",
                                                &[("count", &missing_count.to_string())],
                                            )
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.install_missing(window, cx)
                                        })),
                                )
                            })
                            .when(games > 0 && (missing_count == 0 || any_installing), |d| {
                                d.child(
                                    Button::new("setup-play")
                                        .debug_selector(|| "setup-play".into())
                                        .primary()
                                        .small()
                                        .rounded(PILL)
                                        .icon(IconName::Play)
                                        .label(t("manage.setup.done.open_library"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            irori_ui::hooks::open_emulated_library(None, cx);
                                        }),
                                )
                            }),
                    ),
            )
    }
}
