//! Inline BIOS management actions and status rows for the Add game dialog.

use super::*;

impl SideloadDialog {
    pub(super) fn load_bios(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (bios, engines) = futures::join!(b.bios_statuses(), b.engine_statuses());
            Ok((bios, engines))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((bios, engines)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.bios = bios.into_iter().map(|s| (s.system.clone(), s)).collect();
                this.engine_statuses = engines;
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_bios_files(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("library.sideload.bios.add_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |_, window, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.import_system_bios_files(system_id, paths).await
                });
                cx.spawn_in(window, async move |this, cx| match task.await {
                    Ok(_) => {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.load_bios(window, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        let _ = this.update_in(cx, |this, _, cx| {
                            this.error = Some(format!("{e:#}").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    fn handle_bios_drop(
        &mut self,
        system_id: String,
        dropped: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dropped.is_empty() {
            return;
        }
        let b = backend(cx);
        let task = if dropped.len() == 1 && dropped[0].is_dir() {
            let dir = dropped[0].clone();
            irori_ui::run(
                cx,
                async move { b.set_system_bios_folder(system_id, dir).await },
            )
        } else {
            let files: Vec<PathBuf> = dropped.iter().filter(|p| p.is_file()).cloned().collect();
            if files.is_empty() {
                return;
            }
            irori_ui::run(cx, async move {
                b.import_system_bios_files(system_id, files).await
            })
        };
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(_) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_bios(window, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_bios_folder(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.clear_system_bios_folder(&system_id).await },
        );
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(_) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_bios(window, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn pick_bios_folder(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = crate::dialogs::pick_path(true, t("library.sideload.bios.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = prompt.await else { return };
            let _ = this.update_in(cx, |_, window, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_system_bios_folder(system_id, path).await
                });
                cx.spawn_in(window, async move |this, cx| match task.await {
                    Ok(_) => {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.load_bios(window, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        let _ = this.update_in(cx, |this, _, cx| {
                            this.error = Some(format!("{e:#}").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    pub(super) fn render_bios_row(
        &self,
        sys: &'static irori_engines::System,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let warning = theme.warning;
        let card_bg = theme.secondary.opacity(0.35);

        let primary = theme.primary;
        let drop_bg = theme.drop_target;
        let app = backend(cx).settings.app();
        let own_folder = app
            .system_bios_folders
            .get(&sys.id)
            .filter(|s| !s.trim().is_empty())
            .cloned();
        let has_own_folder = own_folder.is_some();
        let bios_folder = own_folder.unwrap_or_else(|| app.bios_folder.clone());
        let has_folder = !bios_folder.trim().is_empty();
        let bios_path = PathBuf::from(&bios_folder);
        let sys_id_for_pick = sys.id.clone();
        let sys_id_for_files = sys.id.clone();
        let sys_id_for_drop = sys.id.clone();
        let sys_id_for_clear = sys.id.clone();

        let format_files = |status: &SystemBios, state: FileState| -> String {
            status
                .files
                .iter()
                .filter(|f| f.state == state)
                .take(3)
                .map(|f| match &f.region {
                    Some(r) => format!("{} ({r})", f.name),
                    None => f.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };

        let (icon, status_color, status_text) = match self.bios.get(&sys.id) {
            Some(status) => match status.state {
                SystemState::Ready => (
                    IconName::CircleCheck,
                    success,
                    t("library.sideload.bios.ready"),
                ),
                SystemState::Missing => (
                    IconName::TriangleAlert,
                    warning,
                    t_args(
                        "library.sideload.bios.missing",
                        &[("files", &format_files(status, FileState::Missing))],
                    ),
                ),
                SystemState::Unrecognized => (
                    IconName::TriangleAlert,
                    warning,
                    t_args(
                        "library.sideload.bios.unrecognized",
                        &[("files", &format_files(status, FileState::Unrecognized))],
                    ),
                ),
                SystemState::Optional => (
                    IconName::Info,
                    muted,
                    t_args(
                        "library.sideload.bios.optional",
                        &[("files", &format_files(status, FileState::Missing))],
                    ),
                ),
            },
            None => {
                let names: String = sys
                    .bios
                    .files
                    .iter()
                    .take(3)
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    IconName::Cpu,
                    muted,
                    t_args("library.sideload.bios.checking", &[("files", &names)]),
                )
            }
        };

        let folder_line: SharedString = if has_folder {
            bios_folder.into()
        } else {
            t("library.sideload.bios.not_chosen")
        };

        h_flex()
            .id("sideload-bios-card")
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(rems(0.75))
            .bg(card_bg)
            .border_1()
            .border_color(if status_color == warning {
                warning.opacity(0.45)
            } else {
                hairline
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_bios_drop(sys_id_for_drop.clone(), paths.paths(), window, cx)
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .min_w_0()
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .text_color(status_color)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if status_color == muted {
                                        fg
                                    } else {
                                        status_color
                                    })
                                    .truncate()
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(folder_line),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when(has_folder, |row| {
                        row.child(
                            Button::new("sideload-open-bios-folder")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("library.sideload.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&bios_path)),
                        )
                    })
                    .when(has_own_folder, |row| {
                        row.child(
                            Button::new("sideload-clear-bios-folder")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::X)
                                .tooltip(t("library.sideload.bios.clear_folder"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_bios_folder(sys_id_for_clear.clone(), window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("sideload-add-bios-file")
                            .outline()
                            .xsmall()
                            .icon(IconName::File)
                            .label(t("library.sideload.bios.add_file"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_bios_files(sys_id_for_files.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new("sideload-choose-bios")
                            .outline()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .label(t("library.sideload.bios.choose"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_bios_folder(sys_id_for_pick.clone(), window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn register_detected_emulator(
        &mut self,
        manifest: std::sync::Arc<irori_engines::EngineManifest>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let engine_id = manifest.id.clone();
        let engine_name = manifest.name.clone();
        let selected_sys = self.selected_rom_system(cx);
        let had_ready = selected_sys.as_deref().is_some_and(|sys| {
            irori_engines::choices_for(sys).iter().any(|c| {
                self.engine_statuses
                    .iter()
                    .any(|st| st.manifest.id == c.engine && st.plays(c))
            })
        });
        let suggested_title = super::helpers::title_from_executable(&path);
        let task = irori_ui::run(cx, async move {
            b.set_engine_program(&engine_id, Some(path)).await?;
            b.set_engine_default(&engine_id, "custom").await?;
            if !had_ready
                && let Some(sys_id) = selected_sys
                && manifest.systems.iter().any(|s| s == &sys_id)
            {
                let choice = irori_engines::EngineRef {
                    engine: engine_id,
                    core: None,
                };
                b.set_system_engine(&sys_id, Some(&choice));
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(()) => {
                    this.executable
                        .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    if suggested_title
                        .as_deref()
                        .is_some_and(|s| text(&this.title, cx).eq_ignore_ascii_case(s))
                    {
                        this.title
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    }
                    this.error = None;
                    this.load_bios(window, cx);
                    irori_ui::toast::Toast::success(t_args(
                        "library.sideload.emulator_exe_registered",
                        &[("engine", &engine_name)],
                    ))
                    .push(window, cx);
                    cx.notify();
                }
                Err(e) => {
                    crate::notify_error(
                        t_args(
                            "library.sideload.emulator_exe_register_failed",
                            &[("engine", &engine_name)],
                        ),
                        &e,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn render_emulator_exe_warning(
        &self,
        manifest: std::sync::Arc<irori_engines::EngineManifest>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.theme();
        let warning = theme.warning;
        let muted = theme.muted_foreground;
        let warn_fg = irori_ui::style::legible(
            warning,
            &[theme.secondary, theme.background],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let engine_name = manifest.name.clone();
        h_flex()
            .id("sideload-emulator-exe-warning")
            .debug_selector(|| "sideload-emulator-exe-warning".into())
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(rems(0.75))
            .bg(warning.opacity(0.10))
            .border_1()
            .border_color(warning.opacity(0.45))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .flex_shrink_0()
                            .text_color(warn_fg),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(warn_fg)
                                    .child(t("library.sideload.emulator_exe_warning_title")),
                            )
                            .child(div().text_xs().text_color(muted).child(t_args(
                                "library.sideload.emulator_exe_warning_body",
                                &[("engine", &engine_name)],
                            ))),
                    ),
            )
            .child(
                Button::new("sideload-register-emulator")
                    .debug_selector(|| "sideload-register-emulator".into())
                    .primary()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .label(t_args(
                        "library.sideload.emulator_exe_register",
                        &[("engine", &engine_name)],
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.register_detected_emulator(manifest.clone(), path.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }
}
