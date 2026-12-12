//! Structured 2-column Bento layout and `Render` implementation for
//! [`OptiscalerPanel`].

use super::*;

/// Minimum viewport width (in `rem`) for 2-column OptiScaler Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;

pub(super) fn opti_reset_btn(
    id: &'static str,
    overridden: bool,
    busy: bool,
    on_reset: fn(&mut OptiscalerPanel, &mut Window, &mut Context<OptiscalerPanel>),
    cx: &mut Context<OptiscalerPanel>,
) -> Option<AnyElement> {
    overridden.then(|| {
        Button::new(ElementId::Name(id.into()))
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCcw)
            .tooltip(t("settings.field.use_default"))
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| on_reset(this, window, cx)))
            .into_any_element()
    })
}

pub(super) fn opti_section_box(
    title: SharedString,
    trailing: Option<SharedString>,
    body: gpui_kit::Div,
    cx: &App,
) -> gpui_kit::Div {
    let muted_fg = cx.theme().muted_foreground;
    v_flex()
        .w_full()
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px_1()
                .child(irori_ui::style::caption(title, cx))
                .when_some(trailing, |row, tag| {
                    row.child(div().text_xs().text_color(muted_fg).child(tag))
                }),
        )
        .child(group_panel(cx).overflow_hidden().child(body))
}

pub(super) fn opti_mini_select(
    tip_key: &'static str,
    label: SharedString,
    help: SharedString,
    reset: Option<AnyElement>,
    control: AnyElement,
    muted_fg: gpui_kit::Hsla,
) -> gpui_kit::Div {
    v_flex()
        .flex_1()
        .min_w(rems(11.))
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_1()
                .child(label_with_tooltip(
                    label,
                    Some((SharedString::new_static(tip_key), help)),
                    muted_fg,
                ))
                .children(reset),
        )
        .child(control)
}

impl OptiscalerPanel {
    fn render_ready(
        &self,
        status: &OptiscalerStatus,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let muted_fg = cx.theme().muted_foreground;
        let border = hairline_color(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let installed = status.manifest.is_some();
        let show_cards = installed || self.pre_install_open;

        let reset_btn = |id: &'static str,
                         overridden: bool,
                         on_reset: fn(&mut Self, &mut Window, &mut Context<Self>),
                         cx: &mut Context<Self>| {
            opti_reset_btn(id, overridden, busy, on_reset, cx)
        };

        let section_box = |title: SharedString, body: gpui_kit::Div, cx: &App| {
            opti_section_box(title, None, body, cx)
        };

        let inline_row = |top_border: bool,
                          tip_key: &'static str,
                          label: SharedString,
                          help: SharedString,
                          reset: Option<AnyElement>,
                          control: AnyElement| {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_3()
                .when(top_border, |r| r.border_t_1().border_color(border))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(label_with_tooltip(
                            label,
                            Some((SharedString::new_static(tip_key), help)),
                            muted_fg,
                        ))
                        .children(reset),
                )
                .child(div().flex_shrink_0().child(control))
        };

        let mini_select = |tip_key: &'static str,
                           label: SharedString,
                           help: SharedString,
                           reset: Option<AnyElement>,
                           control: AnyElement| {
            opti_mini_select(tip_key, label, help, reset, control, muted_fg)
        };

        let bento_grid = show_cards.then(|| {
            // --- Card L1: Setup & integration ---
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
            let setup_body = v_flex()
                .w_full()
                .child(inline_row(
                    false,
                    "opti-channel",
                    self.labels.channel_label.clone(),
                    self.labels.channel_help.clone(),
                    reset_btn(
                        "optiscaler-reset-channel",
                        self.config.channel != self.global_config.channel,
                        |this, window, cx| {
                            let next = this.global_config.channel;
                            this.set_channel(next, window, cx);
                        },
                        cx,
                    ),
                    channel_rail.into_any_element(),
                ))
                .child(inline_row(
                    true,
                    "opti-driver",
                    self.labels.driver_label.clone(),
                    self.labels.driver_help.clone(),
                    reset_btn(
                        "optiscaler-reset-driver",
                        self.config.gpu_driver != self.global_config.gpu_driver,
                        |this, _, cx| {
                            let next = this.global_config.gpu_driver;
                            this.set_driver(next, cx);
                        },
                        cx,
                    ),
                    driver_rail.into_any_element(),
                ))
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_start()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(mini_select(
                            "opti-proxy",
                            self.labels.proxy_label.clone(),
                            self.labels.proxy_help.clone(),
                            reset_btn(
                                "optiscaler-reset-proxy",
                                self.config.proxy_dll != self.global_config.proxy_dll,
                                |this, window, cx| {
                                    this.config.proxy_dll = this.global_config.proxy_dll;
                                    this.config_initialized = true;
                                    this.sync_selects(window, cx);
                                    cx.notify();
                                },
                                cx,
                            ),
                            capsule_input_shell(cx)
                                .w_full()
                                .child(
                                    Select::new(&self.proxy_select)
                                        .id("optiscaler-proxy-dll")
                                        .appearance(false)
                                        .accessibility_label(self.labels.proxy_label.clone())
                                        .disabled(busy)
                                        .w_full(),
                                )
                                .into_any_element(),
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(rems(11.))
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap_1()
                                        .child(label_with_tooltip(
                                            self.labels.shortcut_label.clone(),
                                            Some((
                                                SharedString::new_static("opti-shortcut"),
                                                self.labels.shortcut_help.clone(),
                                            )),
                                            muted_fg,
                                        ))
                                        .when(can_apply_all, |row| {
                                            row.child(
                                                Button::new("optiscaler-shortcut-apply-all")
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded(CAPSULE_RADIUS)
                                                    .label(self.labels.shortcut_apply_all.clone())
                                                    .tooltip(
                                                        self.labels.shortcut_apply_all_tip.clone(),
                                                    )
                                                    .disabled(busy)
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.apply_shortcut_to_all_games(
                                                                window, cx,
                                                            )
                                                        },
                                                    )),
                                            )
                                        }),
                                )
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
                                )
                                .children(reset_btn(
                                    "optiscaler-reset-optipatcher",
                                    self.config.enable_optipatcher
                                        != self.global_config.enable_optipatcher,
                                    |this, _, cx| {
                                        this.config.enable_optipatcher =
                                            this.global_config.enable_optipatcher;
                                        this.config_initialized = true;
                                        cx.notify();
                                    },
                                    cx,
                                )),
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
                );

            // --- Card L2: Upscaling & spoofing ---
            let show_spoof_dxgi = !is_nvidia || self.config.spoof_dxgi.is_some();
            let eff_fsr4 = self.config.effective_fsr4_mode();
            let default_fsr4 = self.global_config.effective_fsr4_mode();
            let show_fsr4_mode = !is_nvidia || eff_fsr4 != Fsr4GpuMode::Auto;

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

            let upscaling_body = v_flex()
                .w_full()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_start()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .child(mini_select(
                            "opti-dx12",
                            self.labels.dx12_upscaler_label.clone(),
                            self.labels.dx12_upscaler_help.clone(),
                            reset_btn(
                                "optiscaler-reset-dx12-upscaler",
                                self.config.dx12_upscaler != UpscalerChoice::Auto,
                                |this, window, cx| {
                                    this.config.dx12_upscaler = UpscalerChoice::Auto;
                                    this.config_initialized = true;
                                    this.sync_selects(window, cx);
                                    cx.notify();
                                },
                                cx,
                            ),
                            capsule_input_shell(cx)
                                .w_full()
                                .child(
                                    Select::new(&self.dx12_upscaler_select)
                                        .id("optiscaler-dx12-upscaler")
                                        .appearance(false)
                                        .accessibility_label(
                                            self.labels.dx12_upscaler_label.clone(),
                                        )
                                        .disabled(busy)
                                        .w_full(),
                                )
                                .into_any_element(),
                        ))
                        .child(mini_select(
                            "opti-dx11",
                            self.labels.dx11_upscaler_label.clone(),
                            self.labels.dx11_upscaler_help.clone(),
                            reset_btn(
                                "optiscaler-reset-dx11-upscaler",
                                self.config.dx11_upscaler != UpscalerChoice::Auto,
                                |this, window, cx| {
                                    this.config.dx11_upscaler = UpscalerChoice::Auto;
                                    this.config_initialized = true;
                                    this.sync_selects(window, cx);
                                    cx.notify();
                                },
                                cx,
                            ),
                            capsule_input_shell(cx)
                                .w_full()
                                .child(
                                    Select::new(&self.dx11_upscaler_select)
                                        .id("optiscaler-dx11-upscaler")
                                        .appearance(false)
                                        .accessibility_label(
                                            self.labels.dx11_upscaler_label.clone(),
                                        )
                                        .disabled(busy)
                                        .w_full(),
                                )
                                .into_any_element(),
                        )),
                )
                .when(show_spoof_dxgi, |col| {
                    col.child(inline_row(
                        true,
                        "opti-spoof-dxgi",
                        self.labels.spoof_dxgi_label.clone(),
                        self.labels.spoof_dxgi_help.clone(),
                        reset_btn(
                            "optiscaler-reset-spoof-dxgi",
                            self.config.spoof_dxgi.is_some(),
                            |this, _, cx| {
                                this.config.spoof_dxgi = None;
                                this.config_initialized = true;
                                cx.notify();
                            },
                            cx,
                        ),
                        spoof_dxgi_group.into_any_element(),
                    ))
                })
                .when(show_fsr4_mode, |col| {
                    col.child(inline_row(
                        true,
                        "opti-fsr4-mode",
                        self.labels.fsr4_mode_label.clone(),
                        self.labels.fsr4_mode_help.clone(),
                        reset_btn(
                            "optiscaler-reset-fsr4-mode",
                            eff_fsr4 != default_fsr4,
                            |this, _, cx| {
                                let def = this.global_config.effective_fsr4_mode();
                                this.config.fsr4_gpu_mode = def;
                                this.config.force_fsr4_i8 = def.uses_int8();
                                this.config_initialized = true;
                                cx.notify();
                            },
                            cx,
                        ),
                        fsr4_mode_group.into_any_element(),
                    ))
                });

            let left_col = v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .child(section_box(self.labels.card_setup.clone(), setup_body, cx))
                .child(section_box(
                    self.labels.card_upscaling.clone(),
                    upscaling_body,
                    cx,
                ));

            let right_col = v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .child(self.render_latency_card(busy, cx))
                .child(self.render_framegen_card(busy, cx));

            let viewport_rem = f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size());
            if viewport_rem >= TWO_COL_MIN_REM {
                h_flex()
                    .w_full()
                    .gap_5()
                    .items_start()
                    .child(left_col)
                    .child(right_col)
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_4()
                    .child(left_col)
                    .child(right_col)
                    .into_any_element()
            }
        });

        v_flex()
            .w_full()
            .max_w(rems(84.))
            .gap_4()
            .child(self.render_hero_card(status, cx))
            .children(bento_grid)
            .into_any_element()
    }
}

impl Render for OptiscalerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                this.refresh_language(window, cx);
            });
        }
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(self.labels.unsupported.clone(), cx))
                .into_any_element();
        }
        let body: AnyElement = if self.busy == Some(Busy::Installing) {
            group_panel(cx)
                .max_w(rems(84.))
                .child(self.render_installing(cx))
                .into_any_element()
        } else {
            match &self.load {
                Load::Idle | Load::Loading => group_panel(cx)
                    .max_w(rems(84.))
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
                        .max_w(rems(84.))
                        .child(field_row(row, retry, cx))
                        .into_any_element()
                }
                Load::Ready(status) => self.render_ready(status, window, cx),
            }
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}
