//! 3-lane master-detail Pipeline strip (`Upscaling & spoofing`, `Frame
//! generation`, `Low latency`), active lane editor shell, and pinned
//! Apply/Discard save bar for [`OptiscalerPanel`].

use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use irori_ui::style::{KeyboardFocusable as _, legible};
use irori_ui::surface::{hairline_strong, hover_wash};

use super::*;

struct LaneTileSpec {
    id: &'static str,
    lane: OptiLane,
    icon: IconName,
    title: SharedString,
    value: SharedString,
    detail: SharedString,
    modified: bool,
    conflict_tip: Option<SharedString>,
    busy: bool,
}

impl OptiscalerPanel {
    pub(super) fn render_pipeline_lanes(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let conflict = self.has_frame_gen_conflict(cx);

        let up_value = upscaler_label(self.config.dx12_upscaler, &self.labels);
        let dx11_str = upscaler_label(self.config.dx11_upscaler, &self.labels);
        let eff_fsr4 = self.config.effective_fsr4_mode();
        let up_detail: SharedString = if !is_nvidia && eff_fsr4 != Fsr4GpuMode::Auto {
            format!(
                "{} {} · FSR 4 {}",
                self.labels.dx11_upscaler_label,
                dx11_str,
                fsr4_mode_label(eff_fsr4, &self.labels)
            )
            .into()
        } else {
            format!("{} {}", self.labels.dx11_upscaler_label, dx11_str).into()
        };

        let fg_value = fg_output_label(self.config.fg_output, &self.labels);
        let fg_detail: SharedString = format!(
            "{} {}",
            self.labels.fg_input_label,
            fg_input_label(self.config.fg_input, &self.labels)
        )
        .into();

        let eff_ll = self.config.effective_low_latency();
        let reflex_str = reflex_label(self.config.force_reflex, &self.labels);
        let (lat_value, lat_detail): (SharedString, SharedString) = if is_nvidia {
            (
                reflex_str,
                format!(
                    "{} · {}",
                    self.labels.reflex_label, self.labels.ll_native_nvapi
                )
                .into(),
            )
        } else {
            let val = low_latency_label(eff_ll, &self.labels);
            let auto_suffix = (eff_ll == LowLatencyOutput::Auto)
                .then(|| {
                    if cfg!(target_os = "linux") {
                        host_has_amd_gpu().then(|| self.labels.ll_hint_auto_vk.as_ref())
                    } else {
                        Some(self.labels.ll_hint_auto_al2.as_ref())
                    }
                })
                .flatten();
            let det = match auto_suffix {
                Some(hint) => format!("{}: {} · {}", self.labels.reflex_label, reflex_str, hint),
                None => format!("{}: {}", self.labels.reflex_label, reflex_str),
            };
            (val, det.into())
        };

        let conflict_tip = conflict.as_ref().map(|engine| {
            t_args(
                "settings.optiscaler.fg_conflict",
                &[("engine", engine.as_ref())],
            )
        });

        let tiles = [
            LaneTileSpec {
                id: "optiscaler-lane-upscaling",
                lane: OptiLane::Upscaling,
                icon: IconName::Scaling,
                title: self.labels.card_upscaling.clone(),
                value: up_value,
                detail: up_detail,
                modified: self.lane_modified(OptiLane::Upscaling),
                conflict_tip: None,
                busy,
            },
            LaneTileSpec {
                id: "optiscaler-lane-framegen",
                lane: OptiLane::FrameGen,
                icon: IconName::FastForward,
                title: self.labels.card_framegen.clone(),
                value: fg_value,
                detail: fg_detail,
                modified: self.lane_modified(OptiLane::FrameGen),
                conflict_tip,
                busy,
            },
            LaneTileSpec {
                id: "optiscaler-lane-latency",
                lane: OptiLane::Latency,
                icon: IconName::Gauge,
                title: self.labels.card_latency.clone(),
                value: lat_value,
                detail: lat_detail,
                modified: self.lane_modified(OptiLane::Latency),
                conflict_tip: None,
                busy,
            },
        ];

        let mut strip = h_flex().w_full().flex_wrap().gap_3().items_stretch();
        for tile in tiles {
            strip = strip.child(self.render_lane_tile(tile, cx));
        }
        strip.into_any_element()
    }

    fn render_lane_tile(&self, tile: LaneTileSpec, cx: &mut Context<Self>) -> AnyElement {
        let LaneTileSpec {
            id,
            lane,
            icon,
            title,
            value,
            detail,
            modified,
            conflict_tip,
            busy,
        } = tile;
        let selected = self.active_lane == Some(lane);
        let theme = cx.theme();
        let (primary, warning, fg, muted_fg, secondary) = (
            theme.primary,
            theme.warning,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
        );
        let border = hairline_color(cx);
        let strong_border = hairline_strong(cx);
        let hover = hover_wash(cx);
        let icon_fg = if selected {
            legible(
                primary,
                &[theme.background, secondary],
                irori_ui::style::ICON_CONTRAST,
                cx,
            )
        } else {
            muted_fg
        };
        let changed_tip = self.labels.changed_tip.clone();

        let halo = div()
            .size(rems(1.75))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .when(selected, |d| {
                d.bg(primary.opacity(0.14))
                    .border_color(primary.opacity(0.45))
            })
            .when(!selected, |d| {
                d.bg(secondary.opacity(0.7)).border_color(strong_border)
            })
            .child(Icon::new(icon).xsmall().text_color(icon_fg));

        v_flex()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex_1()
            .min_w(rems(11.5))
            .min_h(rems(6.25))
            .p_3p5()
            .gap_1()
            .rounded(theme.radius_lg)
            .border_1()
            .bg(if selected {
                primary.opacity(0.08)
            } else {
                theme.secondary.opacity(0.45)
            })
            .border_color(if selected {
                primary.opacity(0.55)
            } else {
                border
            })
            .when(!busy, |d| {
                d.cursor_pointer()
                    .keyboard_focusable(cx)
                    .when(!selected, |d| {
                        d.hover(move |s| s.bg(hover).border_color(strong_border))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_lane = if this.active_lane == Some(lane) {
                            None
                        } else {
                            Some(lane)
                        };
                        cx.notify();
                    }))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(halo)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if selected { fg } else { muted_fg })
                                    .child(title),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(conflict_tip, |row, tip| {
                                row.child(
                                    div()
                                        .id(ElementId::Name(format!("{id}-conflict").into()))
                                        .size(rems(0.45))
                                        .rounded_full()
                                        .bg(warning)
                                        .tooltip(move |window, cx| {
                                            irori_ui::tooltip::plain(tip.clone(), window, cx)
                                        }),
                                )
                            })
                            .when(modified, |row| {
                                row.child(
                                    div()
                                        .id(ElementId::Name(format!("{id}-modified").into()))
                                        .size(rems(0.45))
                                        .rounded_full()
                                        .bg(primary)
                                        .tooltip(move |window, cx| {
                                            irori_ui::tooltip::plain(
                                                changed_tip.clone(),
                                                window,
                                                cx,
                                            )
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pt_1p5()
                    .text_lg()
                    .font_semibold()
                    .truncate()
                    .child(value),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .truncate()
                    .child(detail),
            )
            .into_any_element()
    }

    pub(super) fn render_lane_editor(
        &self,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lane = self.active_lane?;
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let primary = cx.theme().primary;
        let border = hairline_color(cx);

        let (title, stack_tag, body) = match lane {
            OptiLane::Upscaling => (
                self.labels.card_upscaling.clone(),
                Some(if is_nvidia {
                    self.labels.driver_nvidia.clone()
                } else {
                    self.labels.driver_mesa_auto.clone()
                }),
                self.render_upscaling_editor(busy, cx),
            ),
            OptiLane::FrameGen => (
                self.labels.card_framegen.clone(),
                None,
                self.render_framegen_editor(busy, cx),
            ),
            OptiLane::Latency => (
                self.labels.card_latency.clone(),
                Some(if is_nvidia {
                    self.labels.ll_native_nvapi.clone()
                } else {
                    self.labels.ll_via_fakenvapi.clone()
                }),
                self.render_latency_editor(busy, cx),
            ),
        };

        let reset_btn = self.lane_modified(lane).then(|| {
            Button::new("optiscaler-lane-reset")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(self.labels.reset.clone())
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| this.reset_lane(lane, cx)))
        });

        Some(
            group_panel(cx)
                .overflow_hidden()
                .border_color(primary.opacity(0.45))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_sm().font_semibold().child(title))
                                .when_some(stack_tag, |row, tag| {
                                    row.child(neutral_pill_tag(tag, cx))
                                }),
                        )
                        .children(reset_btn),
                )
                .child(body)
                .into_any_element(),
        )
    }

    /// Pinned footer save bar rendered by [`crate::game_view::GameSettingsView`]
    /// below the scroll container when an installed OptiScaler has unsaved edits.
    pub(crate) fn render_save_bar(&self, entity: Entity<Self>, cx: &App) -> Option<AnyElement> {
        let status = self.status()?;
        let manifest = status.manifest.as_ref()?;
        if !manifest.complete || self.busy.is_some() {
            return None;
        }
        let count = pending_change_count(status, &self.config, self.chosen_exe.as_deref());
        if count == 0 {
            return None;
        }

        let channel_changed = manifest
            .optiscaler
            .as_ref()
            .is_some_and(|inst| inst.channel != self.config.channel);
        let apply_label = if channel_changed {
            let ch_label = match self.config.channel {
                OptiscalerChannel::Stable => self.labels.channel_stable.as_ref(),
                OptiscalerChannel::Nightly => self.labels.channel_nightly.as_ref(),
            };
            t_args(
                "settings.optiscaler.switch_channel",
                &[("channel", ch_label)],
            )
        } else {
            self.labels.apply.clone()
        };

        let count_str = count.to_string();
        let detail = if count == 1 {
            t("settings.optiscaler.pending_one")
        } else {
            t_args(
                "settings.optiscaler.pending_other",
                &[("count", count_str.as_str())],
            )
        };

        let theme = cx.theme();
        let (primary, warning, muted_fg) = (theme.primary, theme.warning, theme.muted_foreground);

        let discard_entity = entity.clone();
        let apply_entity = entity;

        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .px_5()
                .py_3()
                .border_t_1()
                .border_color(primary.opacity(0.45))
                .bg(theme.background)
                .child(
                    h_flex()
                        .id("optiscaler-save-bar")
                        .debug_selector(|| "optiscaler-save-bar".into())
                        .w_full()
                        .max_w(rems(64.))
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(semantic_pill_tag(
                                    self.labels.status_unsaved.clone(),
                                    warning,
                                    cx,
                                ))
                                .child(div().text_xs().text_color(muted_fg).child(detail)),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("optiscaler-discard")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(self.labels.discard.clone())
                                        .on_click(move |_, window, cx| {
                                            discard_entity.update(cx, |this, cx| {
                                                this.discard_pending_changes(window, cx);
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("optiscaler-apply")
                                        .primary()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::Check)
                                        .label(apply_label)
                                        .on_click(move |_, window, cx| {
                                            apply_entity.update(cx, |this, cx| {
                                                if channel_changed {
                                                    this.install(window, cx);
                                                } else {
                                                    this.apply_config(window, cx);
                                                }
                                            });
                                        }),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
