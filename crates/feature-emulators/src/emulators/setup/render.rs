//! Rendering for the unified single-screen ROM folders and emulation setup modal.

use super::*;

impl SetupGuide {
    fn render_media_section(
        &self,
        games: usize,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if games == 0 {
            return None;
        }
        let progress = backend(cx).screenscraper_progress();
        let auto_on = models(cx)
            .settings
            .read(cx)
            .app
            .screenscraper
            .auto_scrape_new_roms;
        let connected = self
            .ss_status
            .as_ref()
            .is_some_and(|s| s.configured && s.username.is_some());

        let (left, right): (AnyElement, AnyElement) = if progress.active {
            let label = if progress.paused {
                t("manage.setup.media.paused")
            } else {
                let done = progress.done.to_string();
                let total = progress.total.to_string();
                t_args(
                    "manage.setup.media.progress",
                    &[("done", &done), ("total", &total)],
                )
            };
            (
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(if progress.paused {
                        Icon::new(IconName::Pause)
                            .xsmall()
                            .text_color(c.muted)
                            .into_any_element()
                    } else {
                        Spinner::new().xsmall().into_any_element()
                    })
                    .child(div().text_sm().child(label))
                    .into_any_element(),
                btn("setup-media-stop", t("manage.setup.media.stop"))
                    .ghost()
                    .on_click(|_, _, cx| backend(cx).screenscraper_cancel())
                    .into_any_element(),
            )
        } else {
            let desc = if connected && auto_on {
                t("manage.setup.media.auto_on")
            } else {
                t("manage.setup.media.desc")
            };
            let action = btn("setup-media-download", t("manage.setup.media.download"))
                .icon(IconName::Download)
                .disabled(self.scanning)
                .on_click(cx.listener(|this, _, window, cx| this.download_media(window, cx)));
            let action = if connected && auto_on {
                action.ghost()
            } else {
                action.outline()
            };
            (
                muted_xs(desc, cx).into_any_element(),
                action.into_any_element(),
            )
        };

        let row = h_flex()
            .id("setup-media-row")
            .gap_3()
            .py_2()
            .px_3()
            .items_center()
            .justify_between()
            .child(div().flex_1().min_w_0().child(left))
            .child(right)
            .into_any_element();

        Some(
            v_flex()
                .pt_2p5()
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    SectionCard::new()
                        .first(true)
                        .title(t("manage.setup.media.heading"))
                        .rows(vec![row]),
                )
                .into_any_element(),
        )
    }

    fn render_pending_emulators(
        &self,
        choices: &[(String, usize, Option<EngineRef>, bool)],
        host: Host,
        has_fp: bool,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pending: Vec<_> = choices
            .iter()
            .filter(|(_, _, ch, ready)| !*ready || self.choice_progress(ch.as_ref(), cx).is_some())
            .collect();
        if pending.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = pending
            .into_iter()
            .map(|(system, count, choice, ready)| {
                let name = system_name(system);
                let progress = self.choice_progress(choice.as_ref(), cx);
                let row_install = (!*ready && progress.is_none())
                    .then(|| {
                        let ch = choice.as_ref()?;
                        let st = self
                            .statuses
                            .as_ref()?
                            .iter()
                            .find(|s| s.manifest.id == ch.engine)?;
                        can_install_choice(ch, st, host, has_fp)
                            .then(|| (ch.clone(), st.is_installed()))
                    })
                    .flatten();
                let state: AnyElement = if let Some(pct) = progress {
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(Spinner::new().xsmall())
                        .when_some(pct, |r, p| {
                            r.child(muted_xs(
                                t_args(
                                    "manage.emulators.progress.percent",
                                    &[("percent", &format!("{p:.0}"))],
                                ),
                                cx,
                            ))
                        })
                        .into_any_element()
                } else if *ready {
                    semantic_pill(t("manage.emulators.system.ready"), c.success, cx)
                        .into_any_element()
                } else if let Some((ch, eng_inst)) = row_install {
                    btn(
                        ElementId::Name(format!("setup-install-{system}").into()),
                        t("manage.emulators.install"),
                    )
                    .outline()
                    .icon(IconName::Download)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        install_choice(&ch, eng_inst, cx);
                        this.ensure_ticker(window, cx);
                    }))
                    .into_any_element()
                } else {
                    neutral_pill(t("manage.setup.emulators.to_install"), cx).into_any_element()
                };
                let engine = choice.as_ref().map(choice_name).unwrap_or_default();
                let closed_source = choice
                    .as_ref()
                    .and_then(|ch| irori_engines::engine(&ch.engine))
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
                            .child(muted_xs(meta, cx).truncate()),
                    )
                    .child(state)
                    .into_any_element()
            })
            .collect();
        Some(
            v_flex()
                .pt_2p5()
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    SectionCard::new()
                        .first(true)
                        .title(t("manage.setup.emulators.heading"))
                        .header_trailing(info_tip(
                            "setup-emulators-tip",
                            t("manage.setup.emulators.intro"),
                            cx,
                        ))
                        .rows(rows),
                )
                .into_any_element(),
        )
    }

    fn render_bios_section(
        &self,
        counts: &BTreeMap<String, usize>,
        detected: Option<DetectedBiosFolder>,
        demote_banner_cta: bool,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let drop_bg = cx.theme().drop_target;
        let primary = cx.theme().primary;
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
                let name = system_name(system);
                let drop_sys = system.clone();
                let pick_sys = system.clone();
                let pick_name = name.clone();
                let add_file_btn = btn(
                    ElementId::Name(format!("setup-bios-file-{system}").into()),
                    t("manage.emulators.bios.add_file"),
                )
                .outline()
                .icon(IconName::File)
                .disabled(self.scanning)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_bios_files_for_system(
                        pick_sys.clone(),
                        pick_name.clone(),
                        window,
                        cx,
                    );
                }));
                let open_btn = btn(
                    ElementId::Name(format!("setup-bios-open-{system}").into()),
                    t("manage.emulators.card.bios"),
                )
                .outline()
                .icon(IconName::Cpu)
                .disabled(self.scanning)
                .on_click(|_, window, cx| {
                    close_then_open(window, cx, |w, cx| {
                        crate::emulators::bios_dialog::open_bios_dialog(w, cx);
                    });
                });
                Some(
                    h_flex()
                        .id(ElementId::Name(format!("setup-bios-{system}").into()))
                        .gap_2()
                        .py_2()
                        .px_3()
                        .items_center()
                        .justify_between()
                        .drag_over::<ExternalPaths>(move |style, _, _, _| {
                            style.bg(drop_bg).border_color(primary)
                        })
                        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                            this.import_bios_files_for_system(
                                drop_sys.clone(),
                                paths.paths().to_vec(),
                                window,
                                cx,
                            );
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(label_xs(name))
                                .child(
                                    div().text_xs().text_color(c.warn_fg).truncate().child(text),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(add_file_btn)
                                .child(open_btn),
                        )
                        .into_any_element(),
                )
            })
            .collect();
        if bios_rows.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .gap_2()
                .pt_2p5()
                .border_t_1()
                .border_color(c.hairline)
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
                .when_some(detected, |col, det| {
                    let label = detected_bios_label(&det, 3);
                    let action = btn(
                        "setup-use-detected-bios",
                        t("manage.emulators.bios.use_detected"),
                    )
                    .map(|b| {
                        if demote_banner_cta {
                            b.outline()
                        } else {
                            b.primary()
                        }
                    })
                    .disabled(self.scanning)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_detected_bios(det.clone(), window, cx)
                    }))
                    .into_any_element();
                    col.child(status_banner_card(
                        "setup-detected-bios-banner",
                        IconName::FolderSearch,
                        c.info,
                        None,
                        label,
                        Some(action),
                        cx,
                    ))
                })
                .child(SectionCard::new().rows(bios_rows))
                .into_any_element(),
        )
    }

    fn render_found_box(
        &self,
        entries: &[(String, PathBuf)],
        selected_paths: Vec<PathBuf>,
        demote_cta: bool,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut sys_counts: HashMap<&str, usize> = HashMap::new();
        for (sys_id, _) in entries {
            *sys_counts.entry(sys_id.as_str()).or_insert(0) += 1;
        }
        let checkboxes: Vec<AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(ix, (sys_id, path))| {
                let base = system_name(sys_id);
                let src_lbl = self.found_source_label(path);
                let label = if sys_counts.get(sys_id.as_str()).copied().unwrap_or(0) > 1 {
                    let tag = src_lbl
                        .as_ref()
                        .map(|s| s.to_string())
                        .or_else(|| {
                            path.parent()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                        })
                        .unwrap_or_else(|| path.display().to_string());
                    format!("{base} ({tag})")
                } else {
                    base
                };
                let tip: SharedString = match src_lbl {
                    Some(src) => format!("{src} · {}", path.display()).into(),
                    None => path.display().to_string().into(),
                };
                let toggle_path = path.clone();
                div()
                    .id(ElementId::Name(format!("setup-found-wrap-{ix}").into()))
                    .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                    .child(
                        Checkbox::new(SharedString::from(format!("setup-found-sys-{ix}")))
                            .label(label)
                            .checked(!self.excluded_found.contains(path))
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
        let found_systems = entries.len();
        let add_btn = btn("setup-add-found", t("manage.setup.folders.add_found"))
            .debug_selector(|| "setup-add-found".into())
            .map(|b| if demote_cta { b.outline() } else { b.primary() })
            .disabled(self.scanning || self.selected_found_paths().is_empty())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_folders(selected_paths.clone(), window, cx);
            }));

        v_flex()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .bg(c.info.opacity(0.09))
            .border_1()
            .border_color(c.info.opacity(0.32))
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
                            .child(Icon::new(IconName::FolderSearch).small().text_color(c.info))
                            .child(
                                label_xs(if found_systems == 1 {
                                    t("manage.rom_sources.found_one")
                                } else {
                                    t_args(
                                        "manage.rom_sources.found_other",
                                        &[("count", &found_systems.to_string())],
                                    )
                                })
                                .flex_1()
                                .min_w_0(),
                            ),
                    )
                    .child(add_btn),
            )
            .child(h_flex().gap_3().flex_wrap().children(checkboxes))
            .into_any_element()
    }
    fn matching_detected_bios(
        &self,
        counts: &BTreeMap<String, usize>,
    ) -> Option<DetectedBiosFolder> {
        self.detected_bios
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
            .cloned()
    }

    fn render_primary_cta(
        &self,
        games: usize,
        missing_count: usize,
        selected_found: Vec<PathBuf>,
        matching_detected_bios: Option<DetectedBiosFolder>,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let any_installing = !self.ops.read(cx).running.is_empty();
        let pending_steps = usize::from(!selected_found.is_empty())
            + usize::from(matching_detected_bios.is_some())
            + usize::from(games > 0 && missing_count > 0 && !any_installing);
        if pending_steps >= 2 {
            Some(
                btn("setup-all-btn", t("manage.setup.set_up_all"))
                    .debug_selector(|| "setup-all-btn".into())
                    .primary()
                    .small()
                    .icon(IconName::Download)
                    .disabled(self.scanning)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_up_all(
                            selected_found.clone(),
                            matching_detected_bios.clone(),
                            window,
                            cx,
                        );
                    })),
            )
        } else if games > 0 && missing_count > 0 && !any_installing {
            let label = if missing_count == 1 {
                t("manage.setup.emulators.install_one")
            } else {
                t_args(
                    "manage.setup.emulators.install_other",
                    &[("count", &missing_count.to_string())],
                )
            };
            Some(
                btn("setup-install-all", label)
                    .debug_selector(|| "setup-install-all".into())
                    .primary()
                    .small()
                    .icon(IconName::Download)
                    .on_click(cx.listener(|this, _, window, cx| this.install_missing(window, cx))),
            )
        } else if games > 0 {
            Some(
                btn("setup-play", t("manage.setup.done.open_library"))
                    .debug_selector(|| "setup-play".into())
                    .primary()
                    .small()
                    .icon(IconName::Play)
                    .on_click(|_, window, cx| {
                        window.close_dialog(cx);
                        irori_ui::hooks::open_emulated_library(None, cx);
                    }),
            )
        } else {
            None
        }
    }
}

impl Render for SetupGuide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        if self.language.changed() {
            self.folder_selects.clear();
        }
        let report = irori_ui::store_ports::emulation_port(cx)
            .map(|s| s.scan_report())
            .unwrap_or_default();
        let (folder_rows_data, has_configured_folders) = {
            let app = &models(cx).settings.read(cx).app;
            (
                folders::collect_folder_rows(app, &report),
                !app.rom_folders.is_empty(),
            )
        };
        let folder_rows = self.render_folder_rows(&folder_rows_data, window, cx);
        let counts = self.counts(cx);
        let games: usize = counts.values().sum();
        let choices = self.choices(cx);
        let missing_count = choices
            .iter()
            .filter(|(_, _, ch, ready)| ch.is_some() && !*ready)
            .count();
        let any_installing = !self.ops.read(cx).running.is_empty();
        let found_add = self
            .found
            .as_ref()
            .map(|f| f.add.clone())
            .unwrap_or_default();
        let found_unplayable = self
            .found
            .as_ref()
            .map(|f| f.unplayable.clone())
            .unwrap_or_default();
        let selected_found = self.selected_found_paths();
        let matching_detected_bios = self.matching_detected_bios(&counts);
        let pending_steps = usize::from(!selected_found.is_empty())
            + usize::from(matching_detected_bios.is_some())
            + usize::from(games > 0 && missing_count > 0 && !any_installing);
        let show_set_up_all = pending_steps >= 2;
        let emulators_section = self.render_pending_emulators(
            &choices,
            Host::current(),
            irori_engines::flatpak::is_available(),
            &c,
            cx,
        );
        let bios_section = self.render_bios_section(
            &counts,
            matching_detected_bios.clone(),
            show_set_up_all,
            &c,
            cx,
        );
        let media_section = self.render_media_section(games, &c, cx);

        let is_empty = folder_rows.is_empty()
            && found_add.is_empty()
            && found_unplayable.is_empty()
            && choices.is_empty()
            && !self.scanning;
        let scanning = self.scanning;
        let add_folder_btn = |primary: bool, small: bool, cx: &mut Context<Self>| {
            btn("setup-add-folder", t("manage.emulators.folders.add"))
                .debug_selector(|| "setup-add-folder".into())
                .map(|b| if primary { b.primary() } else { b.outline() })
                .when(small, |b| b.small())
                .icon(IconName::FolderPlus)
                .disabled(scanning)
                .on_click(cx.listener(|this, _, window, cx| this.pick_rom_folders(window, cx)))
        };

        let folders_body: AnyElement = if is_empty {
            let add_btn = add_folder_btn(true, true, cx).into_any_element();
            surface_box(cx)
                .w_full()
                .child(inline_empty_state(
                    IconName::Joystick,
                    t("manage.setup.folders.intro"),
                    Some(add_btn),
                    cx,
                ))
                .into_any_element()
        } else {
            let add_primary = games == 0 && found_add.is_empty();
            v_flex()
                .gap_3()
                .when(!found_add.is_empty(), |d| {
                    d.child(self.render_found_box(
                        &found_add,
                        selected_found.clone(),
                        show_set_up_all,
                        &c,
                        cx,
                    ))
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
                .when(!folder_rows.is_empty(), |d| {
                    d.child(
                        SectionCard::new()
                            .first(true)
                            .title(t("manage.setup.active_folders"))
                            .rows(folder_rows),
                    )
                })
                .child(
                    row_between()
                        .gap_2p5()
                        .flex_wrap()
                        .child(add_folder_btn(add_primary, false, cx))
                        .when(self.scanning || has_configured_folders, |row| {
                            row.child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .text_xs()
                                    .text_color(if games > 0 && !self.scanning {
                                        c.success_fg
                                    } else {
                                        c.muted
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

        let rem = window.rem_size();
        let max_body_h = (visible_size(window).height - rem * 15.).max(rem * 12.);
        let primary_cta = self.render_primary_cta(
            games,
            missing_count,
            selected_found,
            matching_detected_bios,
            cx,
        );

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
                    .children(bios_section)
                    .children(media_section),
            ))
            .child(
                row_between()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .gap_2()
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
                            .child(close_btn("setup-close", t("manage.emulators.close")).small())
                            .children(primary_cta),
                    ),
            )
    }
}
