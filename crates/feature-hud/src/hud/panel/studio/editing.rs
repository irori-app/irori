//! Editing for the performance overlay.
use super::*;
impl HudPanel {
    pub(in crate::hud::panel) fn direct_edit(
        &mut self,
        event: &crate::hud::preview::DirectEdit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::hud::preview::DirectEdit;
        self.preview_used = true;
        self.stop_color_guide(cx);
        self.palette_open = false;
        self.layout_open = false;
        if !self.is_editing_profile() {
            return;
        }
        let next = self.next_layout(cx);
        match *event {
            DirectEdit::Move(a, b) => self.edit_mangohud(w, cx, |p| {
                #[cfg(target_os = "linux")]
                if next && p.ungrouped {
                    irori_runtime::next_hud::move_metric(p, a, b);
                    p.mark_custom();
                    return;
                }
                p.move_reading(a, b);
                p.mark_custom()
            }),
            DirectEdit::Scale(n) => self.edit_mangohud_slider(false, w, cx, |p| p.font_scale = n),
            DirectEdit::Value(field) => {
                self.inline_field = field;
                self.inline_slot = Some(ColorSlot::Text);
                self.on_color_popover_change(ColorSlot::Text, true, w, cx);
            }
            DirectEdit::Color(id) => {
                self.inline_field = None;
                #[cfg(target_os = "linux")]
                let id = if next && id >= 16 {
                    irori_runtime::next_hud::metric_group(id)
                } else {
                    id
                };
                if next && id == 6 {
                    return;
                }
                let slot = match id {
                    0 => ColorSlot::Gpu,
                    1 => ColorSlot::Cpu,
                    2 => ColorSlot::Engine,
                    4 => ColorSlot::Vram,
                    5 => ColorSlot::Ram,
                    6 => ColorSlot::Frametime,
                    7 => ColorSlot::Background,
                    _ => ColorSlot::Text,
                };
                self.inline_slot = Some(slot);
                self.on_color_popover_change(slot, true, w, cx);
            }
        }
    }

    pub(super) fn inline_editor(&self, slot: ColorSlot, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            button::{Button, ButtonVariants as _},
            input::Input,
        };
        let input = match slot {
            ColorSlot::Gpu => Some(&self.gpu_label_input),
            ColorSlot::Cpu => Some(&self.cpu_label_input),
            _ => None,
        };

        let p = self.active_mangohud();
        let next = self.next_layout(cx);
        let mut body = irori_ui::settings_widgets::group_panel(cx)
            .debug_selector(|| "hud-inline-editor".into())
            .child(div().debug_selector(move || {
                if slot == ColorSlot::Text {
                    "hud-value-editor".into()
                } else {
                    "hud-label-editor".into()
                }
            }))
            .w_full()
            .rounded_xl()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div().text_sm().font_semibold().child(
                            self.inline_field
                                .map(|field| t(&format!("settings.hud.metric.{field}")))
                                .unwrap_or_else(|| slot.label()),
                        ),
                    )
                    .child(
                        Button::new("finish-inline")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| this.close_inline(cx))),
                    ),
            )
            .when_some(input, |v, i| {
                v.child(
                    h_flex()
                        .gap_1()
                        .child(div().flex_1().child(Input::new(i).small()))
                        .child(crate::hud::panel::helpers::reset_icon_btn(
                            "hud-name-default",
                            t("settings.hud.label.reset"),
                            false,
                            cx.listener(move |this, _, w, cx| {
                                this.edit_mangohud(w, cx, |p| {
                                    if slot == ColorSlot::Gpu {
                                        p.gpu_label_override.clear()
                                    } else {
                                        p.cpu_label_override.clear()
                                    }
                                })
                            }),
                        )),
                )
            })
            .when(
                slot == ColorSlot::Text && (!next || self.inline_field.is_none()),
                |v| {
                    v.child(
                        div()
                            .text_xs()
                            .text_color(UiColors::of(cx).muted)
                            .child(t("settings.hud.shared_values")),
                    )
                },
            );
        if slot == ColorSlot::Background {
            for (key, i, id) in [
                ("settings.hud.background_alpha.label", 2, "hud-alpha-reset"),
                ("settings.hud.round_corners.label", 0, "hud-radius-reset"),
            ] {
                body = body.child(self.render_slider_cell(
                    key,
                    i,
                    id,
                    t("settings.hud.layout.reset_slider"),
                    cx,
                ));
            }
        }
        if slot == ColorSlot::Engine || slot == ColorSlot::Frametime {
            let graph = slot == ColorSlot::Frametime;
            body = body.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(t(if graph {
                        "settings.hud.metric.histogram"
                    } else {
                        "settings.hud.metric.fps_use_label"
                    }))
                    .child(
                        Switch::new("hud-inline-mode")
                            .checked(if graph { p.histogram } else { p.fps_use_label })
                            .on_change(cx.listener(move |this, on: &bool, w, cx| {
                                this.edit_mangohud(w, cx, |p| {
                                    if graph {
                                        p.histogram = *on
                                    } else {
                                        p.fps_use_label = *on
                                    }
                                })
                            })),
                    ),
            );
        }
        body.child(h_flex().justify_center().child(self.color_wheel.clone()))
            .children(self.remove_metric_action(cx))
    }
    pub(in crate::hud::panel) fn close_inline(&mut self, cx: &mut Context<Self>) {
        self.inline_slot = None;
        self.inline_field = None;
        self.open_color_slot = None;
        cx.notify();
    }
    pub(super) fn preview_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.layout_open;
        let id = if layout {
            "hud-layout-panel"
        } else {
            "hud-palette-panel"
        };
        use irori_settings_schema::HudPosition;
        let left = matches!(
            self.active_mangohud().position,
            HudPosition::TopRight | HudPosition::MiddleRight | HudPosition::BottomRight
        );
        div()
            .id(id)
            .debug_selector(move || id.into())
            .absolute()
            .top_2()
            .bottom_12()
            .when(left, |v| v.left_2())
            .when(!left, |v| v.right_2())
            .w(rems(if layout { 28. } else { 23. }))
            .max_w(relative(0.95))
            .rounded_xl()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(UiColors::of(cx).hairline)
            .shadow_lg()
            .p_2()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.palette_open = false;
                this.layout_open = false;
                this.preview.update(cx, |p, cx| p.try_palette(None, cx));
                cx.notify();
            }))
            .child(
                div()
                    .id(if layout {
                        "hud-layout-scroll"
                    } else {
                        "hud-palette-scroll"
                    })
                    .size_full()
                    .child(if layout {
                        self.render_layout_controls(cx)
                    } else {
                        self.studio_colors(cx).into_any_element()
                    })
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }
    pub(super) fn order_controls(&self, cx: &mut Context<Self>) -> Div {
        let next = self.next_layout(cx);
        let selector = self.studio_choice(
            t("settings.hud.organization"),
            [false, true].map(|individual| {
                seg_opt(
                    if individual {
                        "hud-individual"
                    } else {
                        "hud-grouped"
                    },
                    if individual && !next {
                        format!("{} · RAM / VRAM", t("settings.hud.individual")).into()
                    } else if individual {
                        t("settings.hud.individual")
                    } else {
                        t("settings.hud.grouped")
                    },
                    self.active_mangohud().ungrouped == individual,
                    cx.listener(move |this, _, w, cx| {
                        this.edit_mangohud(w, cx, |p| p.ungrouped = individual);
                        this.preview.update(cx, |p, cx| p.flash_order(cx));
                    }),
                )
            }),
            cx,
        );
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(div().flex_1().min_w(rems(19.)).child(selector))
            .child(CapsuleBtn {
                icon: Some(IconName::RotateCcw),
                on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                    this.edit_mangohud(w, cx, |p| {
                        if p.ungrouped {
                            if next {
                                p.next_order.clear()
                            } else {
                                p.reading_order.clear()
                            }
                        } else {
                            p.metric_order.clear()
                        }
                    });
                }))),
                ..CapsuleBtn::ghost("hud-reset-order", t("manage.accounts.priority.reset"))
            })
    }
}
