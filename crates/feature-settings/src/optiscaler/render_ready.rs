//! Upscaling lane editor, collapsible `Setup & integration` disclosure, and
//! `Render` implementation for [`OptiscalerPanel`].

use crate::widgets::disclosure_row;

use super::*;

impl OptiscalerPanel {
    pub(super) fn render_upscaling_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let border = hairline_color(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let show_spoof_dxgi = !is_nvidia || self.config.spoof_dxgi.is_some();
        let eff_fsr4 = self.config.effective_fsr4_mode();
        let show_fsr4_mode = !is_nvidia || eff_fsr4 != Fsr4GpuMode::Auto;

        let dx12_chips = capsule_choice(
            UpscalerChoice::ALL_DX12.iter().map(|&choice| {
                let id = format!("optiscaler-dx12-{}", choice.as_ini_value());
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: upscaler_label(choice, &self.labels),
                    tooltip: None,
                    selected: self.config.dx12_upscaler == choice,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.dx12_upscaler = choice;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                }
            }),
            busy,
            cx,
        );

        let dx11_chips = capsule_choice(
            UpscalerChoice::ALL_DX11_VK.iter().map(|&choice| {
                let id = format!("optiscaler-dx11-{}", choice.as_dx11_vk_ini_value());
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: upscaler_label(choice, &self.labels),
                    tooltip: None,
                    selected: self.config.dx11_upscaler == choice,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.dx11_upscaler = choice;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                }
            }),
            busy,
            cx,
        );

        let fsr4_mode_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("optiscaler-fsr4-auto".into()),
                    debug_id: "optiscaler-fsr4-auto".into(),
                    label: self.labels.tri_auto.clone(),
                    tooltip: None,
                    selected: eff_fsr4 == Fsr4GpuMode::Auto,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.fsr4_gpu_mode = Fsr4GpuMode::Auto;
                        this.config.force_fsr4_i8 = false;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-fsr4-fp8".into()),
                    debug_id: "optiscaler-fsr4-fp8".into(),
                    label: self.labels.fsr4_mode_fp8.clone(),
                    tooltip: None,
                    selected: eff_fsr4 == Fsr4GpuMode::Fp8,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.fsr4_gpu_mode = Fsr4GpuMode::Fp8;
                        this.config.force_fsr4_i8 = false;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-fsr4-int8".into()),
                    debug_id: "optiscaler-fsr4-int8".into(),
                    label: self.labels.fsr4_mode_int8.clone(),
                    tooltip: None,
                    selected: eff_fsr4 == Fsr4GpuMode::Int8,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.fsr4_gpu_mode = Fsr4GpuMode::Int8;
                        this.config.force_fsr4_i8 = true;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-fsr4-lite".into()),
                    debug_id: "optiscaler-fsr4-lite".into(),
                    label: self.labels.fsr4_mode_lite.clone(),
                    tooltip: None,
                    selected: eff_fsr4 == Fsr4GpuMode::Int8Lite,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.fsr4_gpu_mode = Fsr4GpuMode::Int8Lite;
                        this.config.force_fsr4_i8 = true;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let spoof_dxgi_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("optiscaler-spoof-dxgi-auto".into()),
                    debug_id: "optiscaler-spoof-dxgi-auto".into(),
                    label: self.labels.tri_auto.clone(),
                    tooltip: None,
                    selected: self.config.spoof_dxgi.is_none(),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.spoof_dxgi = None;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-spoof-dxgi-on".into()),
                    debug_id: "optiscaler-spoof-dxgi-on".into(),
                    label: self.labels.tri_on.clone(),
                    tooltip: None,
                    selected: self.config.spoof_dxgi == Some(true),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.spoof_dxgi = Some(true);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-spoof-dxgi-off".into()),
                    debug_id: "optiscaler-spoof-dxgi-off".into(),
                    label: self.labels.tri_off.clone(),
                    tooltip: None,
                    selected: self.config.spoof_dxgi == Some(false),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.spoof_dxgi = Some(false);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        v_flex()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(label_with_tooltip(
                        self.labels.dx12_upscaler_label.clone(),
                        Some((
                            SharedString::new_static("opti-dx12"),
                            self.labels.dx12_upscaler_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(dx12_chips),
            )
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(border)
                    .child(label_with_tooltip(
                        self.labels.dx11_upscaler_label.clone(),
                        Some((
                            SharedString::new_static("opti-dx11"),
                            self.labels.dx11_upscaler_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(dx11_chips),
            )
            .when(show_fsr4_mode, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.fsr4_mode_label.clone(),
                            Some((
                                SharedString::new_static("opti-fsr4-mode"),
                                self.labels.fsr4_mode_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(div().flex_shrink_0().child(fsr4_mode_group)),
                )
            })
            .when(show_spoof_dxgi, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.spoof_dxgi_label.clone(),
                            Some((
                                SharedString::new_static("opti-spoof-dxgi"),
                                self.labels.spoof_dxgi_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(div().flex_shrink_0().child(spoof_dxgi_group)),
                )
            })
            .into_any_element()
    }

    fn render_setup_disclosure(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let border = hairline_color(cx);
        let summary = setup_summary(&self.config, self.global_shortcut.as_deref(), &self.labels);

        let body = self.setup_open.then(|| {
            let channel_rail = capsule_choice(
                [
                    SegmentedOption {
                        id: ElementId::Name("optiscaler-channel-stable".into()),
                        debug_id: "optiscaler-channel-stable".into(),
                        label: self.labels.channel_stable.clone(),
                        tooltip: None,
                        selected: self.config.channel == OptiscalerChannel::Stable,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.set_channel(OptiscalerChannel::Stable, window, cx)
                        })),
                    },
                    SegmentedOption {
                        id: ElementId::Name("optiscaler-channel-nightly".into()),
                        debug_id: "optiscaler-channel-nightly".into(),
                        label: self.labels.channel_nightly.clone(),
                        tooltip: None,
                        selected: self.config.channel == OptiscalerChannel::Nightly,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.set_channel(OptiscalerChannel::Nightly, window, cx)
                        })),
                    },
                ],
                busy,
                cx,
            );
            let driver_rail =
                capsule_choice(
                    [
                        SegmentedOption {
                            id: ElementId::Name("optiscaler-driver-mesa".into()),
                            debug_id: "optiscaler-driver-mesa".into(),
                            label: self.labels.driver_mesa_auto.clone(),
                            tooltip: None,
                            selected: self.config.gpu_driver == GpuDriverMode::MesaAuto,
                            on_click: Box::new(cx.listener(|this, _, _, cx| {
                                this.set_driver(GpuDriverMode::MesaAuto, cx)
                            })),
                        },
                        SegmentedOption {
                            id: ElementId::Name("optiscaler-driver-nvidia".into()),
                            debug_id: "optiscaler-driver-nvidia".into(),
                            label: self.labels.driver_nvidia.clone(),
                            tooltip: None,
                            selected: self.config.gpu_driver == GpuDriverMode::Nvidia,
                            on_click: Box::new(cx.listener(|this, _, _, cx| {
                                this.set_driver(GpuDriverMode::Nvidia, cx)
                            })),
                        },
                    ],
                    busy,
                    cx,
                );
            let can_apply_all = self.config.shortcut_key != self.global_shortcut;

            v_flex()
                .w_full()
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .child(label_with_tooltip(
                            self.labels.channel_label.clone(),
                            Some((
                                SharedString::new_static("opti-channel"),
                                self.labels.channel_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(div().flex_shrink_0().child(channel_rail)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.driver_label.clone(),
                            Some((
                                SharedString::new_static("opti-driver"),
                                self.labels.driver_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(div().flex_shrink_0().child(driver_rail)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.proxy_label.clone(),
                            Some((
                                SharedString::new_static("opti-proxy"),
                                self.labels.proxy_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(
                            capsule_input_shell(cx).w(rems(13.)).child(
                                Select::new(&self.proxy_select)
                                    .id("optiscaler-proxy-dll")
                                    .appearance(false)
                                    .accessibility_label(self.labels.proxy_label.clone())
                                    .disabled(busy)
                                    .w_full(),
                            ),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.shortcut_label.clone(),
                            Some((
                                SharedString::new_static("opti-shortcut"),
                                self.labels.shortcut_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .when(can_apply_all, |row| {
                                    row.child(
                                        Button::new("optiscaler-shortcut-apply-all")
                                            .ghost()
                                            .xsmall()
                                            .rounded(CAPSULE_RADIUS)
                                            .label(self.labels.shortcut_apply_all.clone())
                                            .tooltip(self.labels.shortcut_apply_all_tip.clone())
                                            .disabled(busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_shortcut_to_all_games(window, cx)
                                            })),
                                    )
                                })
                                .child(self.key_capture.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(label_with_tooltip(
                                    self.labels.optipatcher_label.clone(),
                                    Some((
                                        SharedString::new_static("opti-patcher"),
                                        self.labels.optipatcher_help.clone(),
                                    )),
                                    muted_fg,
                                ))
                                .child(
                                    Button::new("optiscaler-optipatcher-games")
                                        .ghost()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::ExternalLink)
                                        .accessibility_label(
                                            self.labels.optipatcher_supported_games.clone(),
                                        )
                                        .tooltip(self.labels.optipatcher_supported_games.clone())
                                        .on_click(|_, _, cx| {
                                            cx.open_url(OPTIPATCHER_SUPPORTED_GAMES_URL);
                                        }),
                                ),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                Switch::new("optiscaler-optipatcher")
                                    .checked(self.config.enable_optipatcher)
                                    .disabled(busy)
                                    .accessibility_label(self.labels.optipatcher_label.clone())
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.config.enable_optipatcher = *on;
                                        this.config_initialized = true;
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
        });

        group_panel(cx)
            .overflow_hidden()
            .child(disclosure_row(
                "optiscaler-setup-disclosure",
                Some(IconName::SlidersHorizontal),
                self.labels.card_setup.clone(),
                Some(summary),
                self.setup_open,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.setup_open = !this.setup_open;
                    cx.notify();
                }),
            ))
            .children(body)
            .into_any_element()
    }

    fn render_ready(&self, status: &OptiscalerStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let installed = status.manifest.is_some();
        let muted_fg = cx.theme().muted_foreground;

        let pipeline_block = v_flex()
            .w_full()
            .gap_2p5()
            .when(busy, |d| d.opacity(0.45))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .child(irori_ui::style::caption(
                        self.labels.pipeline_heading.clone(),
                        cx,
                    ))
                    .when(!installed, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(self.labels.applied_on_install.clone()),
                        )
                    }),
            )
            .child(self.render_pipeline_lanes(busy, cx))
            .children(self.render_lane_editor(busy, cx));

        let setup_block = div()
            .w_full()
            .when(busy, |d| d.opacity(0.45))
            .child(self.render_setup_disclosure(busy, cx));

        v_flex()
            .w_full()
            .max_w(rems(64.))
            .gap_4()
            .child(self.render_hero_card(status, cx))
            .child(pipeline_block)
            .child(setup_block)
            .into_any_element()
    }
}

impl Render for OptiscalerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, _, cx| {
                this.refresh_language(cx);
            });
        }
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(self.labels.unsupported.clone(), cx))
                .into_any_element();
        }
        let body: AnyElement = match &self.load {
            Load::Idle | Load::Loading => group_panel(cx)
                .max_w(rems(64.))
                .child(
                    div()
                        .px_4()
                        .py_3()
                        .child(muted(self.labels.checking.clone(), cx)),
                )
                .into_any_element(),
            Load::Failed(e) => {
                let row = RowState {
                    label: self.labels.label.clone(),
                    error: Some(e.clone()),
                    ..Default::default()
                };
                let retry = Button::new("optiscaler-retry")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(self.labels.try_again.clone())
                    .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))
                    .into_any_element();
                group_panel(cx)
                    .max_w(rems(64.))
                    .child(field_row(row, retry, cx))
                    .into_any_element()
            }
            Load::Ready(status) => self.render_ready(status, cx),
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}
