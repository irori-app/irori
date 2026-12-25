//! Top-level Render implementation for the Add game / Sideload dialog.

use gpui_kit::{AnyElement, Hsla};
use irori_ui::theme::UiColors;

use crate::dialogs::{CapsuleBtnExt as _, field_block, outline_btn, track_pill};

use super::helpers::cap_input;
use super::*;

struct PlatformPill {
    id: SharedString,
    debug_id: Option<&'static str>,
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    selected: bool,
}

fn platform_pill(
    spec: PlatformPill,
    on_click: impl Fn(&mut SideloadDialog, &mut Window, &mut Context<SideloadDialog>) + 'static,
    cx: &mut Context<SideloadDialog>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let icon_color = irori_ui::style::legible(
        spec.tint,
        &[c.bg, c.secondary],
        irori_ui::style::ICON_CONTRAST,
        cx,
    );
    track_pill(spec.id, spec.selected, cx)
        .when_some(spec.debug_id, |el, dbg| {
            el.debug_selector(move || dbg.into())
        })
        .flex_1()
        .w_0()
        .min_w_0()
        .justify_center()
        .gap_1p5()
        .py_1()
        .child(
            Icon::new(spec.icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(icon_color),
        )
        .child(div().min_w_0().truncate().child(spec.label))
        .on_click(cx.listener(move |this, _, w, cx| on_click(this, w, cx)))
        .into_any_element()
}

impl SideloadDialog {
    fn selected_sys_hint(
        &self,
        sys: Option<&'static irori_engines::System>,
        cx: &App,
    ) -> SharedString {
        let Some(sys) = sys else {
            return t("library.sideload.emulator_system_hint");
        };
        let choice = if self.s.engine_statuses.is_empty() {
            irori_engines::choices_for(&sys.id).into_iter().next()
        } else {
            backend(cx)
                .system_engine(&sys.id, &self.s.engine_statuses)
                .or_else(|| irori_engines::choices_for(&sys.id).into_iter().next())
        };
        let Some((choice, manifest)) =
            choice.and_then(|c| irori_engines::engine(&c.engine).map(|m| (c, m)))
        else {
            return t("library.sideload.emulator_system_hint");
        };
        let st = self
            .s
            .engine_statuses
            .iter()
            .find(|s| s.manifest.id == choice.engine);
        let ready = st.is_some_and(|s| s.plays(&choice));
        let host = Host::current();
        let auto_install = !ready
            && (manifest.downloadable_on(host)
                || manifest.installable_via_flatpak(host, irori_engines::flatpak::is_available())
                || (choice.core.is_some() && st.is_some_and(|s| s.is_installed())));
        if ready {
            t_args(
                "library.sideload.emulator_system_ready",
                &[("engine", &manifest.name)],
            )
        } else if auto_install {
            t_args(
                "library.sideload.emulator_system_auto_install",
                &[("engine", &manifest.name)],
            )
        } else {
            t_args(
                "library.sideload.emulator_system_engine",
                &[("engine", &manifest.name)],
            )
        }
    }

    fn render_executable_field(
        &self,
        windows: bool,
        active_fg: Hsla,
        c: UiColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let busy = self.installer.is_busy();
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
                    .text_color(c.fg)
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
                        .loading(busy)
                        .disabled(busy)
                        .on_click(cx.listener(|t, _, w, cx| t.run_installer(w, cx))),
                )
            });
        let hint = self
            .remote_path_hint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .filter(|_| text(&self.executable, cx).is_empty())
            .map(str::to_string);
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .w_full()
            .gap_1p5()
            .child(exec_header)
            .child(self.path_row("browse-executable", |d| &d.executable, false, window, cx))
            .when_some(hint, |col, remote| {
                let tip = SharedString::from(remote.clone());
                col.child(
                    h_flex()
                        .id("sideload-remote-path-hint")
                        .w_full()
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .font_family(mono)
                        .text_color(c.muted)
                        .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                        .child(Icon::new(IconName::Info).xsmall().flex_shrink_0())
                        .child(div().min_w_0().truncate().child(t_args(
                            "library.sideload.remote_path_hint",
                            &[("path", &remote)],
                        ))),
                )
            })
    }

    fn render_platform_selector(&self, can_emulate: bool, cx: &mut Context<Self>) -> AnyElement {
        let (c, chart_5, emulated, flatpak_mode, ms_store_mode, platform) = (
            UiColors::of(cx),
            cx.theme().chart_5,
            self.s.emulated,
            self.s.flatpak_mode,
            self.s.ms_store_mode,
            self.platform,
        );
        let can_flatpak = cfg!(target_os = "linux")
            && (self.editing.is_none() || flatpak_mode)
            && self.s.replaces.is_none();
        let can_ms_store = (ms_store_mode || (cfg!(windows) && self.editing.is_none()))
            && self.s.replaces.is_none();
        let mut pills: Vec<AnyElement> = Vec::with_capacity(PLATFORMS.len() + 3);
        for (ix, &p) in PLATFORMS.iter().enumerate() {
            let tint = match p {
                SideloadPlatform::Windows => c.info,
                SideloadPlatform::Linux | SideloadPlatform::Mac => c.warning,
                SideloadPlatform::Browser => c.success,
            };
            pills.push(platform_pill(
                PlatformPill {
                    id: format!("platform-{ix}").into(),
                    debug_id: None,
                    icon: platform_icon(p),
                    tint,
                    label: platform_label(p),
                    selected: !emulated && !flatpak_mode && !ms_store_mode && platform == p,
                },
                move |this, w, cx| {
                    if this.s.emulated
                        || this.s.flatpak_mode
                        || this.s.ms_store_mode
                        || this.platform != p
                    {
                        this.leave_flatpak_mode(p, w, cx);
                        this.leave_ms_store_mode();
                        (
                            this.s.emulated,
                            this.s.rom_auto_switched,
                            this.platform,
                            this.error,
                        ) = (false, None, p, None);
                        cx.notify();
                    }
                },
                cx,
            ));
            if p == SideloadPlatform::Windows && can_ms_store {
                pills.push(platform_pill(
                    PlatformPill {
                        id: SharedString::new_static("platform-ms-store"),
                        debug_id: Some("platform-ms-store"),
                        icon: IconName::Store,
                        tint: c.primary,
                        label: t("library.sideload.platform.ms_store"),
                        selected: !emulated && ms_store_mode,
                    },
                    |this, w, cx| this.enter_ms_store_mode(w, cx),
                    cx,
                ));
            }
            if p == SideloadPlatform::Linux && can_flatpak {
                pills.push(platform_pill(
                    PlatformPill {
                        id: SharedString::new_static("platform-flatpak"),
                        debug_id: Some("platform-flatpak"),
                        icon: IconName::Package,
                        tint: c.primary,
                        label: t("library.sideload.platform.flatpak"),
                        selected: !emulated && flatpak_mode,
                    },
                    |this, w, cx| this.enter_flatpak_mode(w, cx),
                    cx,
                ));
            }
        }
        let emu = can_emulate.then(|| {
            platform_pill(
                PlatformPill {
                    id: SharedString::new_static("platform-emulator"),
                    debug_id: Some("platform-emulator"),
                    icon: IconName::Gamepad2,
                    tint: chart_5,
                    label: t("library.sideload.platform.emulator"),
                    selected: emulated,
                },
                |this, w, cx| {
                    if !this.s.emulated {
                        this.leave_flatpak_mode(this.platform, w, cx);
                        this.leave_ms_store_mode();
                        (this.s.emulated, this.s.rom_auto_switched, this.error) =
                            (true, None, None);
                        this.schedule_rom_detection(w, cx);
                        cx.notify();
                    }
                },
                cx,
            )
        });
        h_flex()
            .id("sideload-platform")
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(c.secondary.opacity(0.42))
            .border_1()
            .border_color(c.hairline)
            .children(pills)
            .children(emu)
            .into_any_element()
    }

    fn append_emulated_fields(
        &self,
        form: gpui_kit::component::form::Form,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::component::form::Form {
        let selected_sys = self
            .selected_rom_system(cx)
            .and_then(|id| irori_engines::systems::get(&id));
        let sys_hint = self.selected_sys_hint(selected_sys, cx);
        let raw_exec = text(&self.executable, cx);
        let emu_warn = (!raw_exec.is_empty())
            .then(|| {
                let path = PathBuf::from(&raw_exec);
                super::rom_systems::detect_emulator_executable(
                    &path,
                    selected_sys.map(|s| s.id.as_str()),
                )
                .map(|m| self.render_emulator_exe_warning(m, path, cx))
            })
            .flatten();
        let bios_row = selected_sys
            .filter(|s| !s.bios.files.is_empty())
            .map(|s| self.render_bios_row(s, cx));
        let file_btn = outline_btn(
            "browse-rom-file",
            t("library.sideload.browse_file"),
            cx.listener(|t, _, w, cx| t.browse(|d| &d.executable, false, w, cx)),
        )
        .with_icon(IconName::File)
        .with_tip(t("library.sideload.rom_file_hint"));
        let folder_btn = outline_btn(
            "browse-rom-folder",
            t("library.sideload.browse_folder"),
            cx.listener(|t, _, w, cx| t.browse_rom_folder(w, cx)),
        )
        .with_icon(IconName::FolderOpen);
        let rom_row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cap_input(&self.executable, window, cx)),
            )
            .child(file_btn)
            .child(folder_btn);
        let sys_block = field_block(
            t("library.sideload.field.system"),
            Some(("sideload-system-hint", sys_hint)),
            Select::new(&self.rom_system_select)
                .placeholder(t("library.sideload.system_placeholder"))
                .into_any_element(),
            cx,
        )
        .w_full();
        form.child(
            field()
                .label(t("library.sideload.field.rom_file"))
                .child(rom_row),
        )
        .when_some(emu_warn, |f, card| {
            f.child(field().label_indent(false).child(card))
        })
        .child(field().label_indent(false).child(sys_block))
        .when_some(bios_row, |f, row| {
            f.child(
                field()
                    .label(t("library.sideload.field.bios"))
                    .description(t("library.sideload.bios.hint"))
                    .child(row),
            )
        })
    }
}

impl Render for SideloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("sideload-art").child(picker.clone());
        }
        if let Some(fetcher) = &self.s.fetcher {
            return v_flex().id("sideload-meta-fetcher").child(fetcher.clone());
        }
        let emulated = self.s.emulated;
        let flatpak = !emulated && self.s.flatpak_mode;
        let ms_store = !emulated && !flatpak && self.s.ms_store_mode;
        let can_emulate = self.editing.is_none()
            && self.s.replaces.is_none()
            && crate::emulation_store(cx).is_some();
        let browser =
            !emulated && !flatpak && !ms_store && self.platform == SideloadPlatform::Browser;
        let windows =
            !emulated && !flatpak && !ms_store && self.platform == SideloadPlatform::Windows;
        let not_installed = self.is_not_installed_mode();
        let (c, active_fg) = (UiColors::of(cx), active_accent(cx));
        let hints = self.render_hints(cx);
        let installer_panel = (windows && !not_installed)
            .then(|| self.render_installer_state(cx))
            .flatten();
        let compat_card = self
            .wine
            .clone()
            .filter(|_| windows && !not_installed)
            .map(|w| self.render_compatibility_card(w, cx));
        let launch_card = (!emulated).then(|| self.render_launch_details_card(window, cx));
        let artwork_panel = self.render_artwork_panel(window, cx);
        let split = visible_size(window).width >= window.rem_size() * 48.;

        let auto_match_strip = self.render_auto_match_strip(window, cx);
        let mut form = v_form()
            .child(
                field()
                    .label(t("library.sideload.field.title"))
                    .child(cap_input(&self.title, window, cx)),
            )
            .when_some(auto_match_strip, |f, strip| {
                f.child(field().label_indent(false).child(strip))
            })
            .child(
                field()
                    .label(t("library.sideload.field.platform"))
                    .child(self.render_platform_selector(can_emulate, cx)),
            );

        if emulated {
            form = self.append_emulated_fields(form, window, cx);
        } else if flatpak {
            let picker = self.render_flatpak_section(window, cx);
            form = form.child(field().label_indent(false).child(picker));
        } else if ms_store {
            let picker = self.render_ms_store_section(window, cx);
            form = form.child(field().label_indent(false).child(picker));
        } else if !browser {
            if self.can_be_not_installed() {
                let toggle = self.render_not_installed_toggle(cx);
                form = form.child(field().label_indent(false).child(toggle));
            }
            if !not_installed {
                let exec_block = self.render_executable_field(windows, active_fg, c, window, cx);
                form = form
                    .child(field().label_indent(false).child(exec_block))
                    .when_some(installer_panel, |f, panel| {
                        f.child(field().label_indent(false).child(panel))
                    });
            }
        } else {
            form = form.child(
                field()
                    .label(t("library.sideload.field.address"))
                    .child(cap_input(&self.url, window, cx)),
            );
        }

        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(form)
            .children(compat_card)
            .children(launch_card);
        let body = if split {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(left)
                .child(div().w(rems(17.5)).flex_shrink_0().child(artwork_panel))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(left)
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
