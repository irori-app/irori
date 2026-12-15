//! Top-level Render implementation for the Add game / Sideload dialog.

use super::*;

impl Render for SideloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("sideload-art").child(picker.clone());
        }
        if let Some(fetcher) = &self.fetcher {
            return v_flex().id("sideload-meta-fetcher").child(fetcher.clone());
        }
        let emulated = self.emulated;
        let can_emulate = self.editing.is_none()
            && self.replaces.is_none()
            && crate::emulation_store(cx).is_some();
        let hints = self.render_hints(cx);
        let browser = !emulated && self.platform == SideloadPlatform::Browser;
        let windows = !emulated && self.platform == SideloadPlatform::Windows;
        let installer_busy = self.installer.is_busy();
        let installer_panel = windows.then(|| self.render_installer_state(cx)).flatten();
        let platform = self.platform;
        let compat_card = self
            .wine
            .clone()
            .filter(|_| windows)
            .map(|wine| self.render_compatibility_card(wine, cx));
        let launch_card = (!emulated).then(|| self.render_launch_details_card(window, cx));
        let artwork_panel = self.render_artwork_panel(window, cx);
        let split = visible_size(window).width >= window.rem_size() * 48.;

        let hairline = irori_ui::surface::hairline_color(cx);
        let active_fg = active_accent(cx);
        let theme = cx.theme();
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let rail_bg = theme.secondary.opacity(0.42);
        let hover_bg = theme.secondary.opacity(0.85);

        let platform_selector = h_flex()
            .id("sideload-platform")
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(rail_bg)
            .border_1()
            .border_color(hairline)
            .children(PLATFORMS.iter().enumerate().map(|(ix, &p)| {
                let selected = !emulated && platform == p;
                let plat_tint = match p {
                    SideloadPlatform::Windows => theme.info,
                    SideloadPlatform::Linux | SideloadPlatform::Mac => theme.warning,
                    SideloadPlatform::Browser => theme.success,
                };
                let icon_color = irori_ui::style::legible(
                    plat_tint,
                    &[theme.background, theme.secondary],
                    irori_ui::style::ICON_CONTRAST,
                    cx,
                );
                h_flex()
                    .id(SharedString::from(format!("platform-{ix}")))
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .justify_center()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .text_xs()
                    .when(selected, |el| {
                        el.bg(primary.opacity(0.18))
                            .border_color(primary.opacity(0.62))
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |el| {
                        el.border_color(transparent_black())
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .child(
                        Icon::new(platform_icon(p))
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(icon_color),
                    )
                    .child(div().min_w_0().truncate().child(platform_label(p)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.emulated || this.platform != p {
                            this.emulated = false;
                            this.rom_auto_switched = None;
                            this.platform = p;
                            this.error = None;
                            let placeholder = env_placeholder(p);
                            this.env_vars
                                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
                            cx.notify();
                        }
                    }))
            }))
            .when(can_emulate, |row| {
                let emu_icon_color = irori_ui::style::legible(
                    theme.chart_5,
                    &[theme.background, theme.secondary],
                    irori_ui::style::ICON_CONTRAST,
                    cx,
                );
                row.child(
                    h_flex()
                        .id("platform-emulator")
                        .debug_selector(|| "platform-emulator".into())
                        .flex_1()
                        .w_0()
                        .min_w_0()
                        .justify_center()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                        .when(emulated, |el| {
                            el.bg(primary.opacity(0.18))
                                .border_color(primary.opacity(0.62))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!emulated, |el| {
                            el.border_color(transparent_black())
                                .text_color(muted)
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                        .child(
                            Icon::new(IconName::Gamepad2)
                                .xsmall()
                                .flex_shrink_0()
                                .text_color(emu_icon_color),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(t("library.sideload.platform.emulator")),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.emulated {
                                this.emulated = true;
                                this.rom_auto_switched = None;
                                this.error = None;
                                this.schedule_rom_detection(window, cx);
                                cx.notify();
                            }
                        })),
                )
            });

        let selected_sys = emulated
            .then(|| {
                self.selected_rom_system(cx)
                    .and_then(|id| irori_engines::systems::get(&id))
            })
            .flatten();
        let selected_sys_hint = emulated.then(|| {
            selected_sys
                .and_then(|sys| {
                    let choice = if self.engine_statuses.is_empty() {
                        irori_engines::choices_for(&sys.id).into_iter().next()
                    } else {
                        backend(cx)
                            .system_engine(&sys.id, &self.engine_statuses)
                            .or_else(|| irori_engines::choices_for(&sys.id).into_iter().next())
                    }?;
                    let manifest = irori_engines::engine(&choice.engine)?;
                    let st = self
                        .engine_statuses
                        .iter()
                        .find(|s| s.manifest.id == choice.engine);
                    let ready = st.is_some_and(|s| s.plays(&choice));
                    let host = Host::current();
                    let has_fp = irori_engines::flatpak::is_available();
                    let auto_install = !ready
                        && (manifest.downloadable_on(host)
                            || manifest.installable_via_flatpak(host, has_fp)
                            || (choice.core.is_some() && st.is_some_and(|s| s.is_installed())));
                    let key = if ready {
                        "library.sideload.emulator_system_ready"
                    } else if auto_install {
                        "library.sideload.emulator_system_auto_install"
                    } else {
                        "library.sideload.emulator_system_engine"
                    };
                    Some(t_args(key, &[("engine", &manifest.name)]))
                })
                .unwrap_or_else(|| t("library.sideload.emulator_system_hint"))
        });
        let raw_exec = text(&self.executable, cx);
        let emulator_exe_warning = (emulated && !raw_exec.is_empty())
            .then(|| {
                let path = PathBuf::from(&raw_exec);
                let pref = selected_sys.map(|s| s.id.as_str());
                super::rom_systems::detect_emulator_executable(&path, pref)
                    .map(|manifest| self.render_emulator_exe_warning(manifest, path, cx))
            })
            .flatten();
        let bios_row = selected_sys
            .filter(|sys| !sys.bios.files.is_empty())
            .map(|sys| self.render_bios_row(sys, cx));

        let mut form_items = v_form()
            .child(field().label(t("library.sideload.field.title")).child(
                crate::dialogs::collection_look::capsule_input(
                    &self.title,
                    None,
                    false,
                    false,
                    window,
                    cx,
                ),
            ))
            .child(
                field()
                    .label(t("library.sideload.field.platform"))
                    .child(platform_selector),
            );
        if emulated {
            form_items = form_items
                .child(
                    field().label(t("library.sideload.field.rom_file")).child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(
                                crate::dialogs::collection_look::capsule_input(
                                    &self.executable,
                                    None,
                                    false,
                                    false,
                                    window,
                                    cx,
                                ),
                            ))
                            .child(
                                Button::new("browse-rom-file")
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::File)
                                    .label(t("library.sideload.browse_file"))
                                    .tooltip(t("library.sideload.rom_file_hint"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse(|d| &d.executable, false, window, cx)
                                    })),
                            )
                            .child(
                                Button::new("browse-rom-folder")
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::FolderOpen)
                                    .label(t("library.sideload.browse_folder"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_rom_folder(window, cx)
                                    })),
                            ),
                    ),
                )
                .when_some(emulator_exe_warning, |form, card| {
                    form.child(field().label_indent(false).child(card))
                })
                .child(
                    field().label_indent(false).child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(fg)
                                            .child(t("library.sideload.field.system")),
                                    )
                                    .when_some(selected_sys_hint.clone(), |row, hint| {
                                        row.child(
                                            div()
                                                .id("sideload-system-hint")
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(muted)
                                                .hover(move |s| s.text_color(fg))
                                                .tooltip(move |window, cx| {
                                                    gpui_kit::component::tooltip::Tooltip::new(
                                                        hint.clone(),
                                                    )
                                                    .build(window, cx)
                                                })
                                                .child(Icon::new(IconName::Info).xsmall()),
                                        )
                                    }),
                            )
                            .child(
                                Select::new(&self.rom_system_select)
                                    .placeholder(t("library.sideload.system_placeholder")),
                            ),
                    ),
                )
                .when_some(bios_row, |form, row| {
                    form.child(
                        field()
                            .label(t("library.sideload.field.bios"))
                            .description(t("library.sideload.bios.hint"))
                            .child(row),
                    )
                });
        } else if !browser {
            let exec_header = h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_medium()
                        .text_color(fg)
                        .child(t("library.sideload.field.executable")),
                )
                .when(windows, |row| {
                    row.child(
                        Button::new("run-installer")
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .text_color(active_fg)
                            .icon(IconName::PackageOpen)
                            .label(t("library.sideload.need_installer"))
                            .tooltip(t("library.sideload.run_installer_tooltip"))
                            .loading(installer_busy)
                            .disabled(installer_busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.run_installer(window, cx)),
                            ),
                    )
                });
            form_items = form_items
                .child(
                    field().label_indent(false).child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(exec_header)
                            .child(self.path_row(
                                "browse-executable",
                                |this| &this.executable,
                                false,
                                window,
                                cx,
                            )),
                    ),
                )
                .when_some(installer_panel, |form, panel| {
                    form.child(field().label_indent(false).child(panel))
                });
        } else {
            form_items =
                form_items.child(field().label(t("library.sideload.field.address")).child(
                    crate::dialogs::collection_look::capsule_input(
                        &self.url, None, false, false, window, cx,
                    ),
                ));
        }

        let left_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(form_items)
            .children(compat_card)
            .children(launch_card);

        let body = if split {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(left_column)
                .child(div().w(rems(17.5)).flex_shrink_0().child(artwork_panel))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(left_column)
                .child(artwork_panel)
                .into_any_element()
        };

        v_flex()
            .image_cache(self.images.clone())
            .id("sideload-form")
            .gap_3p5()
            .children(hints)
            .child(body)
    }
}
