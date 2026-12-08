//! Bento configuration view and Render implementation for OptiscalerPanel.

use super::*;

impl OptiscalerPanel {
    fn render_ready(&self, status: &OptiscalerStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let (border, muted_fg, primary) = {
            let t = cx.theme();
            (t.border, t.muted_foreground, t.primary)
        };

        let reset_btn = |id: &'static str,
                         overridden: bool,
                         on_reset: fn(&mut Self, &mut Window, &mut Context<Self>),
                         cx: &mut Context<Self>|
         -> Option<AnyElement> {
            overridden.then(|| {
                Button::new(ElementId::Name(id.into()))
                    .ghost()
                    .xsmall()
                    .icon(IconName::RotateCcw)
                    .tooltip(t("settings.field.use_default"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| on_reset(this, window, cx)))
                    .into_any_element()
            })
        };

        let bento_card = |icon: IconName, title: SharedString, body: gpui_kit::Div, cx: &App| {
            div().flex_1().min_w(rems(20.5)).child(
                group_panel(cx)
                    .h_full()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2p5()
                            .border_b_1()
                            .border_color(border)
                            .child(Icon::new(icon).xsmall().flex_shrink_0().text_color(primary))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .child(title),
                            ),
                    )
                    .child(body),
            )
        };

        let stacked_field = |label: SharedString,
                             help: SharedString,
                             reset: Option<AnyElement>,
                             control: AnyElement| {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().font_semibold().child(label))
                        .children(reset),
                )
                .child(control)
                .child(div().text_xs().text_color(muted_fg).child(help))
        };

        let switch_field = |label: SharedString,
                            help: SharedString,
                            reset: Option<AnyElement>,
                            control: AnyElement| {
            v_flex()
                .w_full()
                .pt_2p5()
                .border_t_1()
                .border_color(border.opacity(0.65))
                .gap_1()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x_2()
                        .gap_y_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(div().text_xs().font_semibold().child(label))
                                .children(reset),
                        )
                        .child(div().flex_shrink_0().child(control)),
                )
                .child(div().text_xs().text_color(muted_fg).child(help))
        };

        // Card 1: Main
        let can_apply_all = self.config.shortcut_key != self.global_shortcut;
        let main_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.channel_label.clone(),
                self.labels.channel_help.clone(),
                reset_btn(
                    "optiscaler-reset-channel",
                    self.config.channel != self.global_config.channel,
                    |this, window, cx| {
                        let next = this.global_config.channel;
                        this.config.channel = next;
                        this.sync_selects(window, cx);
                        if !matches!(this.load, Load::Idle) && this.busy.is_none() {
                            this.reload(window, cx);
                        } else {
                            cx.notify();
                        }
                    },
                    cx,
                ),
                Select::new(&self.channel_select)
                    .id("optiscaler-channel")
                    .accessibility_label(self.labels.channel_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.driver_label.clone(),
                self.labels.driver_help.clone(),
                reset_btn(
                    "optiscaler-reset-driver",
                    self.config.gpu_driver != self.global_config.gpu_driver,
                    |this, window, cx| {
                        this.config.gpu_driver = this.global_config.gpu_driver;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.driver_select)
                    .id("optiscaler-gpu-driver")
                    .accessibility_label(self.labels.driver_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.proxy_label.clone(),
                self.labels.proxy_help.clone(),
                reset_btn(
                    "optiscaler-reset-proxy",
                    self.config.proxy_dll != self.global_config.proxy_dll,
                    |this, window, cx| {
                        this.config.proxy_dll = this.global_config.proxy_dll;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.proxy_select)
                    .id("optiscaler-proxy-dll")
                    .accessibility_label(self.labels.proxy_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_x_2()
                            .gap_y_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(self.labels.optipatcher_label.clone()),
                                    )
                                    .child(
                                        Button::new("optiscaler-optipatcher-games")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ExternalLink)
                                            .accessibility_label(
                                                self.labels.optipatcher_supported_games.clone(),
                                            )
                                            .tooltip(
                                                self.labels.optipatcher_supported_games.clone(),
                                            )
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
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.optipatcher_help.clone()),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(self.labels.shortcut_label.clone()),
                            )
                            .when(can_apply_all, |row| {
                                row.child(
                                    Button::new("optiscaler-shortcut-apply-all")
                                        .ghost()
                                        .xsmall()
                                        .label(self.labels.shortcut_apply_all.clone())
                                        .tooltip(self.labels.shortcut_apply_all_tip.clone())
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_shortcut_to_all_games(window, cx)
                                        })),
                                )
                            }),
                    )
                    .child(self.key_capture.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.shortcut_help.clone()),
                    ),
            );

        // Card 2: Upscaler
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

        let upscaler_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.dx12_upscaler_label.clone(),
                self.labels.dx12_upscaler_help.clone(),
                reset_btn(
                    "optiscaler-reset-dx12-upscaler",
                    self.config.dx12_upscaler != UpscalerChoice::Auto,
                    |this, window, cx| {
                        this.config.dx12_upscaler = UpscalerChoice::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.dx12_upscaler_select)
                    .id("optiscaler-dx12-upscaler")
                    .accessibility_label(self.labels.dx12_upscaler_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.dx11_upscaler_label.clone(),
                self.labels.dx11_upscaler_help.clone(),
                reset_btn(
                    "optiscaler-reset-dx11-upscaler",
                    self.config.dx11_upscaler != UpscalerChoice::Auto,
                    |this, window, cx| {
                        this.config.dx11_upscaler = UpscalerChoice::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.dx11_upscaler_select)
                    .id("optiscaler-dx11-upscaler")
                    .accessibility_label(self.labels.dx11_upscaler_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(switch_field(
                self.labels.spoof_dxgi_label.clone(),
                self.labels.spoof_dxgi_help.clone(),
                reset_btn(
                    "optiscaler-reset-spoof-dxgi",
                    self.config.spoof_dxgi.is_some(),
                    |this, _, cx| {
                        this.config.spoof_dxgi = None;
                        cx.notify();
                    },
                    cx,
                ),
                spoof_dxgi_group.into_any_element(),
            ))
            .when(cfg!(target_os = "linux"), |col| {
                col.child(switch_field(
                    self.labels.fsr4_upgrade_label.clone(),
                    self.labels.fsr4_upgrade_help.clone(),
                    reset_btn(
                        "optiscaler-reset-fsr4-upgrade",
                        self.config.fsr4_upgrade,
                        |this, _, cx| {
                            this.config.fsr4_upgrade = false;
                            cx.notify();
                        },
                        cx,
                    ),
                    Switch::new("optiscaler-fsr4-upgrade")
                        .checked(self.config.fsr4_upgrade)
                        .disabled(busy)
                        .accessibility_label(self.labels.fsr4_upgrade_label.clone())
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.config.fsr4_upgrade = *on;
                            this.config_initialized = true;
                            cx.notify();
                        }))
                        .into_any_element(),
                ))
            });

        // Card 3: Frame generation
        let streamline_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-auto".into()),
                    debug_id: "optiscaler-streamline-auto".into(),
                    label: self.labels.tri_auto.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing.is_none(),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = None;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-on".into()),
                    debug_id: "optiscaler-streamline-on".into(),
                    label: self.labels.tri_on.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing == Some(true),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = Some(true);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-off".into()),
                    debug_id: "optiscaler-streamline-off".into(),
                    label: self.labels.tri_off.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing == Some(false),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = Some(false);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let framegen_body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(stacked_field(
                self.labels.fg_input_label.clone(),
                self.labels.fg_input_help.clone(),
                reset_btn(
                    "optiscaler-reset-fg-input",
                    self.config.fg_input != FgInput::Auto,
                    |this, window, cx| {
                        this.config.fg_input = FgInput::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.fg_input_select)
                    .id("optiscaler-fg-input")
                    .accessibility_label(self.labels.fg_input_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(stacked_field(
                self.labels.fg_output_label.clone(),
                self.labels.fg_output_help.clone(),
                reset_btn(
                    "optiscaler-reset-fg-output",
                    self.config.fg_output != FgOutput::Auto,
                    |this, window, cx| {
                        this.config.fg_output = FgOutput::Auto;
                        this.sync_selects(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                Select::new(&self.fg_output_select)
                    .id("optiscaler-fg-output")
                    .accessibility_label(self.labels.fg_output_label.clone())
                    .disabled(busy)
                    .w_full()
                    .into_any_element(),
            ))
            .child(switch_field(
                self.labels.streamline_label.clone(),
                self.labels.streamline_help.clone(),
                reset_btn(
                    "optiscaler-reset-streamline",
                    self.config.streamline_spoofing.is_some(),
                    |this, _, cx| {
                        this.config.streamline_spoofing = None;
                        cx.notify();
                    },
                    cx,
                ),
                streamline_group.into_any_element(),
            ));

        let bento_grid = h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_3()
            .child(bento_card(
                IconName::SlidersVertical,
                self.labels.card_main.clone(),
                main_body,
                cx,
            ))
            .child(bento_card(
                IconName::Gpu,
                self.labels.card_upscaler.clone(),
                upscaler_body,
                cx,
            ))
            .child(bento_card(
                IconName::Layers,
                self.labels.card_framegen.clone(),
                framegen_body,
                cx,
            ))
            .child(self.render_latency_card(busy, cx));

        // Footer card: Game program & folder
        let target_folder = self.target_dir(status, cx);
        let open_folder_btn = {
            let folder = target_folder.clone();
            Button::new("optiscaler-open-folder")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderOpen)
                .label(self.labels.open_folder.clone())
                .disabled(folder.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(dir) = &folder {
                        cx.open_with_system(dir);
                    }
                })
        };
        let open_ini_btn = status.manifest.as_ref().map(|m| {
            let ini = m.dir.join("OptiScaler.ini");
            Button::new("optiscaler-open-ini")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FileText)
                .label(t("settings.optiscaler.open_ini"))
                .on_click(move |_, _, cx| cx.open_with_system(&ini))
        });
        let target_card = group_panel(cx).child(field_row(
            RowState {
                label: self.labels.target_label.clone(),
                help: target_summary(status, self.chosen_exe.as_deref(), &self.labels.target_auto),
                ..Default::default()
            },
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("optiscaler-choose")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(self.labels.choose_program.clone())
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.choose_program(window, cx)),
                        ),
                )
                .child(open_folder_btn)
                .children(open_ini_btn)
                .into_any_element(),
            cx,
        ));

        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_status_row(status, cx))
            .child(bento_grid)
            .child(target_card)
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
                .child(self.render_installing(cx))
                .into_any_element()
        } else {
            match &self.load {
                Load::Idle | Load::Loading => group_panel(cx)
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
                        .child(field_row(row, retry, cx))
                        .into_any_element()
                }
                Load::Ready(status) => self.render_ready(status, cx),
            }
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}
