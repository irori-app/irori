//! Rendering for the unified single-screen ROM folders and emulation setup modal.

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
        let warn_fg = legible(warning, &[secondary, bg], TEXT_CONTRAST, cx);
        let success_fg = legible(success, &[secondary, bg], TEXT_CONTRAST, cx);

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
        let found_add_entries = self
            .found
            .as_ref()
            .map(|f| f.add.clone())
            .unwrap_or_default();
        let found_unplayable = self
            .found
            .as_ref()
            .map(|f| f.unplayable.clone())
            .unwrap_or_default();
        let found_systems = found_add_entries.len();
        let selected_found = self.selected_found_paths();
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();

        let bios_rows: Vec<AnyElement> = counts
            .keys()
            .filter_map(|system| {
                let status = self.bios.get(system)?;
                if !matches!(
                    status.state,
                    SystemState::Missing | SystemState::Unrecognized
                ) {
                    return None;
                }
                let (_, text) = bios_line(status)?;
                let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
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
                                .child(div().text_xs().font_semibold().truncate().child(name))
                                .child(div().text_xs().text_color(warn_fg).truncate().child(text)),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("setup-bios-open-{system}").into(),
                            ))
                            .outline()
                            .xsmall()
                            .rounded(PILL)
                            .icon(IconName::Cpu)
                            .label(t("manage.emulators.card.bios"))
                            .disabled(self.scanning)
                            .on_click(|_, window, cx| {
                                let handle = window.window_handle();
                                window.close_dialog(cx);
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        crate::emulators::bios_dialog::open_bios_dialog(window, cx);
                                    });
                                });
                            }),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        let rem = window.rem_size();
        let max_body_h = (visible_size(window).height - rem * 15.).max(rem * 12.);

        let pending_choices: Vec<&(String, usize, Option<EngineRef>, bool)> = choices
            .iter()
            .filter(|(_, _, choice, ready)| {
                !*ready || self.choice_progress(choice.as_ref(), cx).is_some()
            })
            .collect();
        let emulators_section = (!pending_choices.is_empty()).then(|| {
            let rows: Vec<AnyElement> = pending_choices
                .into_iter()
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
                        semantic_pill(t("manage.emulators.system.ready"), success, cx)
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
                        neutral_pill(t("manage.setup.emulators.to_install"), cx).into_any_element()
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
                                            r.child(neutral_pill(
                                                t("manage.emulators.tag.closed_source"),
                                                cx,
                                            ))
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
                        .child(caption(t("manage.setup.emulators.heading"), cx))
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
                        .child(caption(t("manage.emulators.bios.dialog_title"), cx))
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
                            .border_color(info.opacity(0.32))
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

        let add_folder_primary = games == 0 && found_add_entries.is_empty();
        let is_empty_state = folder_rows.is_empty()
            && found_add_entries.is_empty()
            && found_unplayable.is_empty()
            && choices.is_empty()
            && !self.scanning;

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
            let mut sys_occurrences: HashMap<&str, usize> = HashMap::new();
            for (sys_id, _) in &found_add_entries {
                *sys_occurrences.entry(sys_id.as_str()).or_insert(0) += 1;
            }
            let found_checkboxes: Vec<AnyElement> = found_add_entries
                .iter()
                .enumerate()
                .map(|(ix, (sys_id, path))| {
                    let base_name = systems::get(sys_id)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| sys_id.clone());
                    let source_lbl = self.found_source_label(path);
                    let label = if sys_occurrences.get(sys_id.as_str()).copied().unwrap_or(0) > 1 {
                        let tag = source_lbl
                            .as_ref()
                            .map(|s| s.to_string())
                            .or_else(|| {
                                path.parent()
                                    .and_then(|p| p.file_name())
                                    .map(|n| n.to_string_lossy().into_owned())
                            })
                            .unwrap_or_else(|| path.display().to_string());
                        format!("{base_name} ({tag})")
                    } else {
                        base_name
                    };
                    let tip: SharedString = match source_lbl {
                        Some(src) => format!("{src} · {}", path.display()).into(),
                        None => path.display().to_string().into(),
                    };
                    let checked = !self.excluded_found.contains(path);
                    let toggle_path = path.clone();
                    div()
                        .id(ElementId::Name(format!("setup-found-wrap-{ix}").into()))
                        .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                        .child(
                            Checkbox::new(SharedString::from(format!("setup-found-sys-{ix}")))
                                .label(label)
                                .checked(checked)
                                .disabled(self.scanning)
                                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                    if *on {
                                        this.excluded_found.remove(&toggle_path);
                                    } else {
                                        this.excluded_found.insert(toggle_path.clone());
                                    }
                                    cx.notify();
                                })),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .gap_3()
                .when(!found_add_entries.is_empty(), |d| {
                    let paths = selected_found.clone();
                    d.child(
                        v_flex()
                            .gap_2()
                            .p_3()
                            .rounded(radius)
                            .bg(info.opacity(0.09))
                            .border_1()
                            .border_color(info.opacity(0.32))
                            .child(
                                h_flex()
                                    .gap_3()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::FolderSearch)
                                                    .small()
                                                    .text_color(info),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(if found_systems == 1 {
                                                        t("manage.rom_sources.found_one")
                                                    } else {
                                                        t_args(
                                                            "manage.rom_sources.found_other",
                                                            &[(
                                                                "count",
                                                                &found_systems.to_string(),
                                                            )],
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        Button::new("setup-add-found")
                                            .debug_selector(|| "setup-add-found".into())
                                            .xsmall()
                                            .primary()
                                            .rounded(PILL)
                                            .label(t("manage.setup.folders.add_found"))
                                            .disabled(self.scanning || paths.is_empty())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.add_folders(paths.clone(), window, cx);
                                            })),
                                    ),
                            )
                            .child(h_flex().gap_3().flex_wrap().children(found_checkboxes)),
                    )
                })
                .when(!found_unplayable.is_empty(), |d| {
                    d.child(Alert::info(
                        "setup-found-unplayable",
                        t_args(
                            "manage.rom_sources.unplayable",
                            &[("systems", &found_unplayable.join(", "))],
                        ),
                    ))
                })
                .when(has_folders, |d| {
                    d.child(
                        v_flex()
                            .gap_1p5()
                            .child(caption(t("manage.setup.active_folders"), cx))
                            .child(folders_list),
                    )
                })
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .child(
                            Button::new("setup-add-folder")
                                .debug_selector(|| "setup-add-folder".into())
                                .xsmall()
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
                                        success_fg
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
            .child(scrollable_viewport(
                "emulation-setup-viewport",
                max_body_h,
                v_flex()
                    .id("emulation-setup-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .pr_2()
                    .gap_3()
                    .child(folders_body)
                    .children(emulators_section)
                    .children(bios_section),
            ))
            .child(
                h_flex()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(hairline)
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(discrete_link(
                        "setup-launchbox-link",
                        t("manage.emulators.artwork_link"),
                        Some(IconName::ArrowRight),
                        |_, window, cx| {
                            window.close_dialog(cx);
                            irori_ui::navigate(
                                irori_ui::Route::Settings("advanced/artwork".into()),
                                cx,
                            );
                        },
                        cx,
                    ))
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
