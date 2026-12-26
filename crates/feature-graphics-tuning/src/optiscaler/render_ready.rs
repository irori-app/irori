//! Two-column layout. First use prioritizes the target and guidance. Once
//! installed, the visual editor leads and setup stays available on the right.
use super::controls::{header, picker, row};
use super::*;
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use irori_ui::style::KeyboardFocusable as _;

pub(super) fn opti_option<F>(
    id: impl Into<SharedString>,
    label: SharedString,
    selected: bool,
    on_click: F,
) -> SegmentedOption
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let id_str: SharedString = id.into();
    SegmentedOption {
        id: ElementId::Name(id_str.clone()),
        debug_id: id_str.to_string(),
        label,
        tooltip: None,
        selected,
        on_click: Box::new(on_click),
    }
}

impl OptiscalerPanel {
    pub(super) fn render_upscaling_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let show_spoof_dxgi = !is_nvidia || self.config.spoof_dxgi.is_some();
        let eff_fsr4 = self.config.effective_fsr4_mode();
        let show_fsr4_mode = !is_nvidia || eff_fsr4 != Fsr4GpuMode::Auto;

        let dx12_chips = picker(
            "optiscaler-dx12",
            UpscalerChoice::ALL_DX12.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-dx12-{}", choice.as_ini_value()),
                    upscaler_label(choice),
                    self.config.dx12_upscaler == choice,
                    cx.listener(move |this, _, _, cx| {
                        this.config.dx12_upscaler = choice;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
        );

        let dx11_chips = picker(
            "optiscaler-dx11",
            UpscalerChoice::ALL_DX11_VK.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-dx11-{}", choice.as_dx11_vk_ini_value()),
                    upscaler_label(choice),
                    self.config.dx11_upscaler == choice,
                    cx.listener(move |this, _, _, cx| {
                        this.config.dx11_upscaler = choice;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
        );

        let fsr4_mode_group = picker(
            "optiscaler-fsr4",
            [
                ("optiscaler-fsr4-auto", Fsr4GpuMode::Auto, false),
                ("optiscaler-fsr4-fp8", Fsr4GpuMode::Fp8, false),
                ("optiscaler-fsr4-int8", Fsr4GpuMode::Int8, true),
                ("optiscaler-fsr4-lite", Fsr4GpuMode::Int8Lite, true),
            ]
            .map(|(id, mode, force_i8)| {
                opti_option(
                    id,
                    fsr4_mode_label(mode),
                    eff_fsr4 == mode,
                    cx.listener(move |this, _, _, cx| {
                        this.config.fsr4_gpu_mode = mode;
                        this.config.force_fsr4_i8 = force_i8;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
        );

        let spoof_dxgi_group = picker(
            "optiscaler-spoof-dxgi",
            [
                (
                    "optiscaler-spoof-dxgi-auto",
                    t("settings.optiscaler.tri.auto"),
                    None,
                ),
                (
                    "optiscaler-spoof-dxgi-on",
                    t("settings.optiscaler.tri.on"),
                    Some(true),
                ),
                (
                    "optiscaler-spoof-dxgi-off",
                    t("settings.optiscaler.tri.off"),
                    Some(false),
                ),
            ]
            .map(|(id, label, val)| {
                opti_option(
                    id,
                    label,
                    self.config.spoof_dxgi == val,
                    cx.listener(move |this, _, _, cx| {
                        this.config.spoof_dxgi = val;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
        );

        let mut rows = vec![
            row(
                "opti-dx12",
                t("settings.optiscaler.dx12_upscaler.label"),
                None,
                t("settings.optiscaler.dx12_upscaler.help"),
                dx12_chips,
                cx,
            ),
            row(
                "opti-dx11",
                t("settings.optiscaler.dx11_upscaler.label"),
                None,
                t("settings.optiscaler.dx11_upscaler.help"),
                dx11_chips,
                cx,
            ),
        ];
        if show_fsr4_mode {
            rows.push(row(
                "opti-fsr4-mode",
                t("settings.optiscaler.fsr4_mode.label"),
                None,
                t("settings.optiscaler.fsr4_mode.help"),
                fsr4_mode_group,
                cx,
            ));
        }
        if show_spoof_dxgi {
            rows.push(row(
                "opti-spoof-dxgi",
                t("settings.optiscaler.spoof_dxgi.label"),
                Some(t("settings.optiscaler.spoof_dxgi.help")),
                t("settings.optiscaler.spoof_dxgi.help"),
                spoof_dxgi_group,
                cx,
            ));
        }
        divided_stack(rows, cx)
    }

    fn integration(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let driver_rail = picker(
            "optiscaler-driver",
            [
                (
                    "optiscaler-driver-mesa",
                    t("settings.optiscaler.gpu_driver.mesa_auto"),
                    GpuDriverMode::MesaAuto,
                ),
                (
                    "optiscaler-driver-nvidia",
                    t("settings.optiscaler.gpu_driver.nvidia"),
                    GpuDriverMode::Nvidia,
                ),
            ]
            .map(|(id, label, drv)| {
                opti_option(
                    id,
                    label,
                    self.config.gpu_driver == drv,
                    cx.listener(move |this, _, _, cx| this.set_driver(drv, cx)),
                )
            }),
            busy,
        );
        let can_apply_all = self.config.shortcut_key != self.global_shortcut;
        let optipatcher_label = t("settings.optiscaler.optipatcher.label");
        let mut apply_all_btn = CapsuleBtn::ghost(
            "optiscaler-shortcut-apply-all",
            t("settings.optiscaler.shortcut.apply_all"),
        );
        apply_all_btn.size = gpui_kit::component::Size::XSmall;
        apply_all_btn.tooltip = Some(t("settings.optiscaler.defaults.shortcut_help"));
        apply_all_btn.disabled = busy;
        apply_all_btn.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.confirm_shortcut(w, cx)),
        ));

        let mut optipatcher_link = CapsuleBtn::icon_only(
            "optiscaler-optipatcher-games",
            IconName::ExternalLink,
            t("settings.optiscaler.optipatcher.supported_games"),
        );
        optipatcher_link.size = gpui_kit::component::Size::XSmall;
        optipatcher_link.compact = false;
        optipatcher_link.on_click = Some(Box::new(|_, _, cx| {
            cx.open_url(OPTIPATCHER_SUPPORTED_GAMES_URL);
        }));

        let patch = h_flex()
            .items_center()
            .gap_2()
            .child(optipatcher_link)
            .child(
                Switch::new("optiscaler-optipatcher")
                    .checked(self.config.enable_optipatcher)
                    .disabled(busy)
                    .accessibility_label(optipatcher_label.clone())
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.config.enable_optipatcher = *on;
                        this.config_initialized = true;
                        cx.notify();
                    })),
            );
        let proxy = capsule_input_shell(cx).w(rems(10.)).child(
            Select::new(&self.proxy_select)
                .id("optiscaler-proxy-dll")
                .appearance(false)
                .accessibility_label(t("settings.optiscaler.proxy_dll.label"))
                .disabled(busy)
                .w_full(),
        );
        let shortcut = h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(self.key_capture.clone())
            .when(can_apply_all, |r| r.child(apply_all_btn));
        divided_stack(
            vec![
                row(
                    "opti-driver",
                    t("settings.optiscaler.gpu_driver.label"),
                    None,
                    t("settings.optiscaler.gpu_driver.help"),
                    driver_rail,
                    cx,
                ),
                row(
                    "opti-proxy",
                    t("settings.optiscaler.proxy_dll.label"),
                    None,
                    t("settings.optiscaler.proxy_dll.help"),
                    proxy.into_any_element(),
                    cx,
                ),
                row(
                    "opti-patcher",
                    optipatcher_label,
                    None,
                    t("settings.optiscaler.optipatcher.help"),
                    patch.into_any_element(),
                    cx,
                ),
                row(
                    "opti-shortcut",
                    t("settings.optiscaler.shortcut.label"),
                    None,
                    t("settings.optiscaler.shortcut.help"),
                    shortcut.into_any_element(),
                    cx,
                ),
            ],
            cx,
        )
    }

    fn setup(&self, status: &OptiscalerStatus, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let installed = status.manifest.is_some();
        let busy = self.busy.is_some();
        let title = if installed {
            t("settings.optiscaler.card.installed")
        } else {
            t("settings.optiscaler.card.target")
        };
        let icon = if installed {
            IconName::Package
        } else {
            IconName::FileText
        };
        let mut head = header(icon, title, if installed { c.primary } else { c.info }, cx);
        if !installed {
            head = head.child(self.folder_button(status, true, cx));
        }
        let channels = capsule_choice(
            [
                ("optiscaler-channel-stable", OptiscalerChannel::Stable),
                ("optiscaler-channel-nightly", OptiscalerChannel::Nightly),
            ]
            .map(|(id, ch)| {
                opti_option(
                    id,
                    channel_label(ch),
                    self.config.channel == ch,
                    cx.listener(move |this, _, w, cx| this.request_channel(ch, w, cx)),
                )
            }),
            busy,
            cx,
        );
        let hint = if self.config.channel == OptiscalerChannel::Nightly {
            t("settings.optiscaler.guide.nightly")
        } else {
            t("settings.optiscaler.guide.stable")
        };
        let (exe, path) = target_parts(status, self.chosen_exe.as_deref())
            .map(|(name, folder, _)| {
                (
                    SharedString::from(name),
                    SharedString::from(shorten_home(&folder)),
                )
            })
            .unwrap_or_else(|| {
                (
                    t("settings.optiscaler.tri.auto"),
                    t("settings.optiscaler.target.auto"),
                )
            });
        let choose = Button::new("optiscaler-choose")
            .small()
            .outline()
            .debug_selector(|| "optiscaler-choose".into())
            .tooltip(path.clone())
            .accessibility_label(t("settings.optiscaler.choose_program"))
            .icon(IconName::FolderOpen)
            .label(exe)
            .min_h(rems(2.))
            .max_w(rems(11.))
            .disabled(busy)
            .on_click(cx.listener(|this, _, w, cx| this.choose_program(w, cx)));
        let picker =
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(choose)
                .when(self.chosen_exe.is_some(), |tools| {
                    tools.child(
                        Button::new("optiscaler-auto-exe")
                            .small()
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .tooltip(t("settings.reshade.target_auto"))
                            .accessibility_label(t("settings.reshade.target_auto"))
                            .debug_selector(|| "optiscaler-auto-exe".into())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chosen_exe = None;
                                cx.notify();
                            })),
                    )
                });
        let target = row(
            "optiscaler-target-folder",
            t("settings.field.target_exe.label"),
            Some(t("settings.optiscaler.guide.exe")),
            path,
            picker.into_any_element(),
            cx,
        );
        let channel = row(
            "opti-channel",
            t("settings.optiscaler.channel.label"),
            Some(hint),
            t("settings.optiscaler.channel.help"),
            channels,
            cx,
        );
        SectionCard::new()
            .row(head.into_any_element())
            .row(target)
            .row(channel)
            .into_any_element()
    }

    fn guide(&self, status: &OptiscalerStatus, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let shortcut = self
            .config
            .shortcut_key
            .as_deref()
            .or(self.global_shortcut.as_deref())
            .unwrap_or("");
        let steps = [
            t("settings.optiscaler.guide.target"),
            t("settings.optiscaler.guide.upscaler"),
            t_args(
                "settings.optiscaler.guide.menu",
                &[("key", vk_display_name(shortcut).as_ref())],
            ),
        ];
        let rows = steps
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                h_flex()
                    .w_full()
                    .gap_3()
                    .py_2p5()
                    .items_center()
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .justify_center()
                            .items_center()
                            .rounded_full()
                            .size(rems(1.4))
                            .bg(c.info.opacity(0.13))
                            .text_size(rems(0.75))
                            .font_semibold()
                            .child((i + 1).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(rems(0.75))
                            .text_color(c.muted)
                            .child(text),
                    )
                    .into_any_element()
            })
            .collect();
        SectionCard::new()
            .row(
                header(
                    IconName::CirclePlay,
                    t("settings.optiscaler.card.guide"),
                    c.success,
                    cx,
                )
                .id("optiscaler-guide")
                .tooltip({
                    let tip =
                        not_installed_help(status, &self.config, self.global_shortcut.as_deref());
                    move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx)
                })
                .into_any_element(),
            )
            .row(
                div()
                    .px_4()
                    .py_3()
                    .child(divided_stack(rows, cx))
                    .into_any_element(),
            )
            .into_any_element()
    }

    fn fold(
        &self,
        id: &'static str,
        icon: IconName,
        title: SharedString,
        content: Option<AnyElement>,
        toggle: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = content.is_some();
        let c = UiColors::of(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let mut head = header(icon, title, c.muted, cx)
            .id(id)
            .debug_selector(move || id.to_owned())
            .cursor_pointer()
            .keyboard_focusable(cx)
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |p, _, _, cx| {
                toggle(p);
                cx.notify();
            }))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(c.muted),
            );
        if id == "optiscaler-setup-disclosure" {
            let summary = setup_summary(&self.config, self.global_shortcut.as_deref());
            head = head.tooltip(move |w, cx| irori_ui::tooltip::plain(summary.clone(), w, cx));
        }
        SectionCard::new()
            .row(head.into_any_element())
            .opt_row(content)
            .into_any_element()
    }

    fn render_ready(
        &self,
        status: &OptiscalerStatus,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installed = status.manifest.is_some();
        let busy = self.busy.is_some();
        let width = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size()).max(1.);
        let narrow = width < 62. && width > 51.;
        let stack = || {
            v_flex()
                .min_w_0()
                .w_full()
                .gap(rems(if narrow { 0.66 } else { 0.9 }))
        };
        let advanced = self.setup_open.then(|| self.integration(busy, cx));
        let integration = self.fold(
            "optiscaler-setup-disclosure",
            IconName::Settings2,
            if installed {
                t("settings.optiscaler.card.shortcut")
            } else {
                t("settings.optiscaler.card.advanced")
            },
            advanced,
            |p| p.setup_open = !p.setup_open,
            cx,
        );
        let editor = (installed || self.preinstall_open).then(|| {
            stack()
                .child(self.render_pipeline_lanes(busy, narrow || (!installed && width < 73.), cx))
                .children(self.render_lane_editor(busy, cx))
                .into_any_element()
        });
        let setup = stack().child(self.setup(status, cx)).child(integration);
        let (left, right) = if installed {
            let files = self.files_open.then(|| self.files(status, cx));
            (
                stack().children(editor),
                setup.child(self.fold(
                    "optiscaler-files",
                    IconName::FolderOpen,
                    t("settings.optiscaler.card.files"),
                    files,
                    |p| p.files_open = !p.files_open,
                    cx,
                )),
            )
        } else {
            let preinstall = self.fold(
                "optiscaler-adjust",
                IconName::SlidersHorizontal,
                t("settings.optiscaler.card.setup_editor"),
                editor.map(|body| div().p_3().child(body).into_any_element()),
                |p| p.preinstall_open = !p.preinstall_open,
                cx,
            );
            (
                setup,
                stack().child(self.guide(status, cx)).child(preinstall),
            )
        };
        let split = width > 51.;
        let grid = h_flex()
            .w_full()
            .items_start()
            .gap(rems(if narrow { 0.66 } else { 1. }))
            .when(!split, |r| r.flex_col())
            .when(busy, |r| r.opacity(0.55))
            .child(left.when(split, |d| {
                d.flex_1().flex_grow(if width >= 69. {
                    1.36
                } else if narrow {
                    1.
                } else {
                    1.2
                })
            }))
            .child(right.when(split, |d| d.flex_1()));
        stack()
            .child(self.render_hero_card(status, cx))
            .children(self.warnings(status, cx))
            .child(grid)
            .into_any_element()
    }
}

impl Render for OptiscalerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(t("settings.optiscaler.unsupported"), cx))
                .into_any_element();
        }
        let body: AnyElement = match &self.load {
            Load::Idle | Load::Loading => group_panel(cx)
                .max_w(rems(64.))
                .child(
                    div()
                        .px_4()
                        .py_3()
                        .child(muted(t("settings.optiscaler.checking"), cx)),
                )
                .into_any_element(),
            Load::Failed(e) => {
                let row = RowState {
                    label: t("settings.optiscaler.label"),
                    error: Some(e.clone()),
                    ..Default::default()
                };
                let mut retry =
                    CapsuleBtn::outline("optiscaler-retry", t("settings.common.try_again"));
                retry.on_click = Some(Box::new(cx.listener(|this, _, w, cx| this.reload(w, cx))));
                group_panel(cx)
                    .max_w(rems(64.))
                    .child(field_row(row, retry.into_any_element(), cx))
                    .into_any_element()
            }
            Load::Ready(status) => self.render_ready(status, window, cx),
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}
