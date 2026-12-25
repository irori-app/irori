//! Upscaling lane editor, collapsible `Setup & integration` disclosure, and
//! `Render` implementation for [`OptiscalerPanel`].

use irori_ui::settings_widgets::disclosure_row;

use super::*;

pub(super) fn opti_row(
    label: SharedString,
    tip_id: &'static str,
    tip: SharedString,
    stacked: bool,
    control: AnyElement,
) -> AnyElement {
    SettingRow::new(label, control)
        .tooltip(SharedString::new_static(tip_id), tip)
        .stacked(stacked)
        .into_any_element()
}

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

        let dx12_chips = capsule_choice(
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
            cx,
        );

        let dx11_chips = capsule_choice(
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
            cx,
        );

        let fsr4_mode_group = capsule_choice(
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
            cx,
        );

        let spoof_dxgi_group = capsule_choice(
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
            cx,
        );

        let mut rows = vec![
            opti_row(
                t("settings.optiscaler.dx12_upscaler.label"),
                "opti-dx12",
                t("settings.optiscaler.dx12_upscaler.help"),
                true,
                dx12_chips,
            ),
            opti_row(
                t("settings.optiscaler.dx11_upscaler.label"),
                "opti-dx11",
                t("settings.optiscaler.dx11_upscaler.help"),
                true,
                dx11_chips,
            ),
        ];
        if show_fsr4_mode {
            rows.push(opti_row(
                t("settings.optiscaler.fsr4_mode.label"),
                "opti-fsr4-mode",
                t("settings.optiscaler.fsr4_mode.help"),
                false,
                fsr4_mode_group,
            ));
        }
        if show_spoof_dxgi {
            rows.push(opti_row(
                t("settings.optiscaler.spoof_dxgi.label"),
                "opti-spoof-dxgi",
                t("settings.optiscaler.spoof_dxgi.help"),
                false,
                spoof_dxgi_group,
            ));
        }
        divided_stack(rows, cx)
    }

    fn render_setup_disclosure(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let summary = setup_summary(&self.config, self.global_shortcut.as_deref());
        let mut card = SectionCard::new().row(disclosure_row(
            "optiscaler-setup-disclosure",
            Some(IconName::SlidersHorizontal),
            t("settings.optiscaler.card.setup"),
            Some(summary),
            self.setup_open,
            cx,
            cx.listener(|this, _, _, cx| {
                this.setup_open = !this.setup_open;
                cx.notify();
            }),
        ));

        if self.setup_open {
            let channel_rail = capsule_choice(
                [
                    ("optiscaler-channel-stable", OptiscalerChannel::Stable),
                    ("optiscaler-channel-nightly", OptiscalerChannel::Nightly),
                ]
                .map(|(id, ch)| {
                    opti_option(
                        id,
                        channel_label(ch),
                        self.config.channel == ch,
                        cx.listener(move |this, _, w, cx| this.set_channel(ch, w, cx)),
                    )
                }),
                busy,
                cx,
            );
            let driver_rail = capsule_choice(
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
                cx,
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
            apply_all_btn.on_click =
                Some(Box::new(cx.listener(|this, _, w, cx| {
                    this.apply_shortcut_to_all_games(w, cx)
                })));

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

            let mut optipatcher_row = SettingRow::new(
                optipatcher_label.clone(),
                Switch::new("optiscaler-optipatcher")
                    .checked(self.config.enable_optipatcher)
                    .disabled(busy)
                    .accessibility_label(optipatcher_label)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.config.enable_optipatcher = *on;
                        this.config_initialized = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            )
            .tooltip(
                SharedString::new_static("opti-patcher"),
                t("settings.optiscaler.optipatcher.help"),
            );
            optipatcher_row.status = Some(optipatcher_link.into_any_element());

            card = card.rows(vec![
                opti_row(
                    t("settings.optiscaler.channel.label"),
                    "opti-channel",
                    t("settings.optiscaler.channel.help"),
                    false,
                    channel_rail,
                ),
                opti_row(
                    t("settings.optiscaler.gpu_driver.label"),
                    "opti-driver",
                    t("settings.optiscaler.gpu_driver.help"),
                    false,
                    driver_rail,
                ),
                opti_row(
                    t("settings.optiscaler.proxy_dll.label"),
                    "opti-proxy",
                    t("settings.optiscaler.proxy_dll.help"),
                    false,
                    capsule_input_shell(cx)
                        .w(rems(13.))
                        .child(
                            Select::new(&self.proxy_select)
                                .id("optiscaler-proxy-dll")
                                .appearance(false)
                                .accessibility_label(t("settings.optiscaler.proxy_dll.label"))
                                .disabled(busy)
                                .w_full(),
                        )
                        .into_any_element(),
                ),
                opti_row(
                    t("settings.optiscaler.shortcut.label"),
                    "opti-shortcut",
                    t("settings.optiscaler.shortcut.help"),
                    false,
                    h_flex()
                        .items_center()
                        .gap_2()
                        .when(can_apply_all, |row| row.child(apply_all_btn))
                        .child(self.key_capture.clone())
                        .into_any_element(),
                ),
                optipatcher_row.into_any_element(),
            ]);
        }

        card.into_any_element()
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
                        t("settings.optiscaler.pipeline.heading"),
                        cx,
                    ))
                    .when(!installed, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.optiscaler.pipeline.applied_on_install")),
                        )
                    }),
            )
            .child(self.render_pipeline_lanes(busy, cx))
            .children(self.render_lane_editor(busy, cx));

        v_flex()
            .w_full()
            .max_w(rems(64.))
            .gap_4()
            .child(self.render_hero_card(status, cx))
            .child(pipeline_block)
            .child(
                div()
                    .w_full()
                    .when(busy, |d| d.opacity(0.45))
                    .child(self.render_setup_disclosure(busy, cx)),
            )
            .into_any_element()
    }
}

impl Render for OptiscalerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            Load::Ready(status) => self.render_ready(status, cx),
        };
        v_flex().w_full().pt_2().child(body).into_any_element()
    }
}
