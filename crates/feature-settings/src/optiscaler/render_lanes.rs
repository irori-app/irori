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

fn status_dot(id: String, color: gpui_kit::Hsla, tip: SharedString) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .size(rems(0.45))
        .rounded_full()
        .bg(color)
        .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
        .into_any_element()
}

impl OptiscalerPanel {
    pub(super) fn render_pipeline_lanes(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let conflict = self.has_frame_gen_conflict(cx);

        let up_value = upscaler_label(self.config.dx12_upscaler);
        let dx11_label = t("settings.optiscaler.dx11_upscaler.label");
        let dx11_str = upscaler_label(self.config.dx11_upscaler);
        let eff_fsr4 = self.config.effective_fsr4_mode();
        let up_detail: SharedString = if !is_nvidia && eff_fsr4 != Fsr4GpuMode::Auto {
            format!(
                "{dx11_label} {dx11_str} · FSR 4 {}",
                fsr4_mode_label(eff_fsr4)
            )
            .into()
        } else {
            format!("{dx11_label} {dx11_str}").into()
        };

        let (fg_value, fg_detail): (SharedString, SharedString) = if self.config.enable_anr_fg {
            let mult = anr_max_gen_multiplier(self.config.anr_fg_max_generated);
            let detail = match self.config.anr_fg_version.as_deref() {
                Some(ver) if !ver.is_empty() => format!("DLSS-G · {mult}× · {ver}"),
                _ => format!("DLSS-G · {mult}×"),
            };
            (SharedString::new_static("ANR FG"), detail.into())
        } else {
            (
                fg_output_display(self.config.fg_output),
                format!(
                    "{} {}",
                    t("settings.optiscaler.fg_input.label"),
                    fg_input_label(self.config.fg_input)
                )
                .into(),
            )
        };

        let eff_ll = self.config.effective_low_latency();
        let reflex_lbl = t("settings.optiscaler.reflex.label");
        let reflex_str = reflex_label(self.config.force_reflex);
        let (lat_value, lat_detail): (SharedString, SharedString) = if is_nvidia {
            (
                reflex_str,
                format!(
                    "{reflex_lbl} · {}",
                    t("settings.optiscaler.ll.native_nvapi")
                )
                .into(),
            )
        } else {
            let auto_suffix = (eff_ll == LowLatencyOutput::Auto)
                .then(|| {
                    if cfg!(target_os = "linux") {
                        host_has_amd_gpu().then(|| t("settings.optiscaler.ll.hint_auto_vk"))
                    } else {
                        Some(t("settings.optiscaler.ll.hint_auto_al2"))
                    }
                })
                .flatten();
            let det = match auto_suffix {
                Some(hint) => format!("{reflex_lbl}: {reflex_str} · {hint}"),
                None => format!("{reflex_lbl}: {reflex_str}"),
            };
            (low_latency_label(eff_ll), det.into())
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
                title: t("settings.optiscaler.card.upscaling"),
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
                title: t("settings.optiscaler.card.framegen"),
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
                title: t("settings.optiscaler.card.low_latency"),
                value: lat_value,
                detail: lat_detail,
                modified: self.lane_modified(OptiLane::Latency),
                conflict_tip: None,
                busy,
            },
        ];

        h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .items_stretch()
            .children(tiles.into_iter().map(|t| self.render_lane_tile(t, cx)))
            .into_any_element()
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
        let highlight_on = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings;
        let amber_tile = highlight_on && modified;
        let c = UiColors::of(cx);
        let strong_border = hairline_strong(cx);
        let hover = hover_wash(cx);
        let icon_fg = if selected {
            legible(
                c.primary,
                &[c.bg, c.secondary],
                irori_ui::style::ICON_CONTRAST,
                cx,
            )
        } else {
            c.muted
        };

        let halo = div()
            .size(rems(1.75))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .when(selected, |d| {
                d.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.45))
            })
            .when(!selected, |d| {
                d.bg(c.secondary.opacity(0.7)).border_color(strong_border)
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
            .rounded(cx.theme().radius_lg)
            .border_1()
            .bg(if amber_tile {
                c.warning.opacity(0.08)
            } else if selected {
                c.primary.opacity(0.08)
            } else {
                c.secondary.opacity(0.45)
            })
            .border_color(if amber_tile {
                c.warning.opacity(if selected { 0.65 } else { 0.55 })
            } else if selected {
                c.primary.opacity(0.55)
            } else {
                c.hairline
            })
            .when(!busy, |d| {
                d.cursor_pointer()
                    .keyboard_focusable(cx)
                    .when(!selected, |d| {
                        d.hover(move |s| s.bg(hover).border_color(strong_border))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_lane = (this.active_lane != Some(lane)).then_some(lane);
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
                                    .text_color(if selected { c.fg } else { c.muted })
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
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .tooltip(move |w, cx| {
                                            irori_ui::tooltip::plain(tip.clone(), w, cx)
                                        })
                                        .child(
                                            Icon::new(IconName::TriangleAlert)
                                                .xsmall()
                                                .text_color(c.warning),
                                        ),
                                )
                            })
                            .when(modified, |row| {
                                row.child(status_dot(
                                    format!("{id}-modified"),
                                    if highlight_on { c.warning } else { c.primary },
                                    t("settings.optiscaler.pipeline.changed_tip"),
                                ))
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
            .child(div().text_xs().text_color(c.muted).truncate().child(detail))
            .into_any_element()
    }

    pub(super) fn render_lane_editor(
        &self,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lane = self.active_lane?;
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let c = UiColors::of(cx);

        let (title, stack_tag, body) = match lane {
            OptiLane::Upscaling => (
                t("settings.optiscaler.card.upscaling"),
                Some(if is_nvidia {
                    t("settings.optiscaler.gpu_driver.nvidia")
                } else {
                    t("settings.optiscaler.gpu_driver.mesa_auto")
                }),
                self.render_upscaling_editor(busy, cx),
            ),
            OptiLane::FrameGen => (
                t("settings.optiscaler.card.framegen"),
                None,
                self.render_framegen_editor(busy, cx),
            ),
            OptiLane::Latency => (
                t("settings.optiscaler.card.low_latency"),
                Some(if is_nvidia {
                    t("settings.optiscaler.ll.native_nvapi")
                } else {
                    t("settings.optiscaler.ll.via_fakenvapi")
                }),
                self.render_latency_editor(busy, cx),
            ),
        };

        let lane_mod = self.lane_modified(lane);
        let highlight_lane = lane_mod
            && irori_ui::models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .highlight_changed_settings;
        let reset_btn = lane_mod.then(|| {
            let mut btn = CapsuleBtn::ghost("optiscaler-lane-reset", t("settings.framegen.reset"));
            btn.size = gpui_kit::component::Size::XSmall;
            btn.icon = Some(IconName::RotateCcw);
            btn.disabled = busy;
            btn.on_click = Some(Box::new(
                cx.listener(move |this, _, _, cx| this.reset_lane(lane, cx)),
            ));
            btn
        });

        Some(
            group_panel(cx)
                .overflow_hidden()
                .when(highlight_lane, |d| d.bg(c.warning.opacity(0.06)))
                .border_color(if highlight_lane {
                    c.warning.opacity(0.55)
                } else {
                    c.primary.opacity(0.45)
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(c.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_sm().font_semibold().child(title))
                                .when_some(stack_tag, |row, tag| row.child(Pill::neutral(tag))),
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
            let ch_label = channel_label(self.config.channel);
            t_args(
                "settings.optiscaler.switch_channel",
                &[("channel", ch_label.as_ref())],
            )
        } else {
            t("settings.optiscaler.apply")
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

        let c = UiColors::of(cx);
        let discard_entity = entity.clone();
        let mut discard_btn =
            CapsuleBtn::ghost("optiscaler-discard", t("settings.optiscaler.discard"));
        discard_btn.on_click = Some(Box::new(move |_, w, cx| {
            discard_entity.update(cx, |this, cx| this.discard_pending_changes(w, cx));
        }));
        let mut apply_btn = CapsuleBtn::primary("optiscaler-apply", apply_label);
        apply_btn.icon = Some(IconName::Check);
        apply_btn.on_click = Some(Box::new(move |_, w, cx| {
            entity.update(cx, |this, cx| {
                if channel_changed {
                    this.install(w, cx);
                } else {
                    this.apply_config(w, cx);
                }
            });
        }));

        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .px_5()
                .py_3()
                .border_t_1()
                .border_color(c.primary.opacity(0.45))
                .bg(c.bg)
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
                                .child(Pill::tonal(
                                    t("settings.optiscaler.status.unsaved"),
                                    PillTone::Warning,
                                ))
                                .child(div().text_xs().text_color(c.muted).child(detail)),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(discard_btn)
                                .child(apply_btn),
                        ),
                )
                .into_any_element(),
        )
    }
}
