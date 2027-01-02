//! Shared Linux editor. The preview and the controls have independent widths.
use super::helpers::{info_button, metric_tip, seg_opt};
use super::sections::PRESET_SPECS;
use super::*;
use crate::hud::preview::preset_name;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, slider::Slider, switch::Switch};
use gpui_kit::{AnyElement, Div, StatefulInteractiveElement as _, relative};
use irori_settings_schema::HudPreset;
use irori_ui::settings_widgets::capsule_choice;
use irori_ui::{components::CapsuleBtn, theme::UiColors};

fn miniature(preset: HudPreset, cx: &gpui_kit::App) -> Div {
    let c = UiColors::of(cx);
    let mut sample = v_flex()
        .w_full()
        .h(rems(3.25))
        .items_center()
        .justify_center()
        .gap(rems(0.12))
        .rounded(rems(0.42))
        .bg(c.bg)
        .text_size(rems(0.51))
        .line_height(rems(0.62))
        .font_family(cx.theme().mono_font_family.clone());
    match preset {
        HudPreset::MinimalFps => sample.child(div().text_color(c.success).child("FPS 60")),
        HudPreset::HorizontalCompact => sample.child(
            h_flex()
                .gap_1()
                .child(div().text_color(c.success).child("60"))
                .child("│ 82%"),
        ),
        HudPreset::Custom | HudPreset::CustomHorizontal => sample.child(
            Icon::new(IconName::SlidersHorizontal)
                .small()
                .text_color(c.muted),
        ),
        _ => {
            for (label, value, color) in [
                ("GPU", "82%", cx.theme().blue),
                ("CPU", "37%", cx.theme().magenta),
                ("FPS", "60", c.success),
            ] {
                sample = sample.child(
                    h_flex()
                        .gap_1()
                        .child(div().text_color(color).child(label))
                        .child(value),
                );
            }
            if preset == HudPreset::FullDiagnostics {
                sample = sample.child(
                    h_flex().items_end().gap(rems(0.07)).children(
                        [2, 3, 2, 5, 3, 4, 2, 3, 2, 4, 2, 2, 3, 2]
                            .map(|h| div().bg(c.success).w(rems(0.1)).h(rems(h as f32 * 0.08))),
                    ),
                );
            }
            sample
        }
    }
}

impl HudPanel {
    fn studio_presets(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let current = self.active_mangohud().preset;
        let mut choices = PRESET_SPECS;
        if current == HudPreset::CustomHorizontal {
            choices.swap(4, 5);
        }
        h_flex()
            .w_full()
            .gap_1()
            .flex_wrap()
            .children(choices.into_iter().take(5).map(|(id, _, preset)| {
                let selected = current == preset;
                let label = if preset == HudPreset::MinimalFps {
                    SharedString::from("FPS")
                } else {
                    preset_name(if preset == HudPreset::CustomHorizontal {
                        HudPreset::Custom
                    } else {
                        preset
                    })
                };
                v_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .cursor_pointer()
                    .relative()
                    .min_w(rems(4.1))
                    .flex_grow(1.)
                    .gap_1()
                    .px_0p5()
                    .py_1()
                    .items_center()
                    .bg(if selected {
                        c.primary.opacity(0.11)
                    } else {
                        c.bg.opacity(0.5)
                    })
                    .rounded(rems(0.7))
                    .border_1()
                    .border_color(if selected {
                        c.primary.opacity(0.65)
                    } else {
                        c.hairline
                    })
                    .hover(move |x| x.border_color(c.primary))
                    .child(miniature(preset, cx))
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_size(rems(0.70))
                            .text_color(if selected { c.primary } else { c.fg })
                            .child(label.clone()),
                    )
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
                    })
                    .when(selected, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0p5()
                                .right_0p5()
                                .child(Icon::new(IconName::Check).xsmall().text_color(c.primary)),
                        )
                    })
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        this.preview
                            .update(cx, |p, cx| p.inspect(on.then_some(preset), cx))
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.edit_mangohud(w, cx, |p| p.apply_preset(preset))
                    }))
            }))
    }
    pub(super) fn next_layout(&self, cx: &gpui_kit::App) -> bool {
        cfg!(target_os = "linux")
            && self.game.use_next.unwrap_or(self.global.use_next)
            && self.fps_form.as_ref().is_some_and(|v| !v.gamescope(cx))
    }
    fn monitoring_enabled(&self) -> bool {
        match self.scope {
            HudPanelScope::Global => self.effective_global_mode() != GlobalHudMode::Off,
            _ => {
                matches!(
                    self.game.mode,
                    GameHudMode::Custom | GameHudMode::MangoHudUserConfig
                ) || self.game.mode == GameHudMode::InheritGlobal
                    && self.effective_global_mode() != GlobalHudMode::Off
            }
        }
    }
    fn monitoring_card(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let enabled = self.monitoring_enabled();
        let status = if enabled { c.success } else { c.muted };
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .rounded_lg()
                            .p_1p5()
                            .bg(status.opacity(0.1))
                            .child(Icon::new(IconName::Activity).small().text_color(status)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.hud.monitoring")),
                    ),
            )
            .child(
                Switch::new("hud-monitoring")
                    .checked(enabled)
                    .on_change(cx.listener(|this, on: &bool, w, cx| match this.scope {
                        HudPanelScope::Global => this.set_global_mode(
                            if *on {
                                this.global.restored_source()
                            } else {
                                GlobalHudMode::Off
                            },
                            w,
                            cx,
                        ),
                        _ => this.set_game_mode(
                            if *on {
                                if this.game.last_mode == GameHudMode::MangoHudUserConfig {
                                    GameHudMode::MangoHudUserConfig
                                } else if this.game.last_mode == GameHudMode::InheritGlobal
                                    && this.effective_global_mode() != GlobalHudMode::Off
                                {
                                    GameHudMode::InheritGlobal
                                } else {
                                    GameHudMode::Custom
                                }
                            } else {
                                GameHudMode::Disabled
                            },
                            w,
                            cx,
                        ),
                    })),
            );
        let custom = CapsuleBtn {
            icon: Some(if self.customizing {
                IconName::Check
            } else {
                IconName::SlidersHorizontal
            }),
            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                this.inline_slot = None;
                this.customizing = !this.customizing;
                this.open_color_slot = None;
                cx.notify();
            }))),
            ..CapsuleBtn::outline(
                "hud-studio-customize",
                t(if self.customizing {
                    "settings.hud.done"
                } else {
                    "settings.hud.edit_title"
                }),
            )
        };
        if self.customizing && self.is_editing_profile() {
            return h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(div().font_semibold().child(t("settings.hud.edit_title")))
                .child(custom);
        }
        let settings = h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(custom)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("settings.hud.shortcut_title")),
                    )
                    .child(info_button(
                        "hud-studio-shortcut-info",
                        if cfg!(target_os = "linux") {
                            metric_tip(
                                "settings.hud.toggle_hud.help",
                                "settings.hud.shortcut.wayland_note",
                            )
                        } else {
                            t("settings.hud.toggle_hud.help")
                        },
                    ))
                    .debug_selector(|| "hud-studio-shortcut".into())
                    .child(self.quick_shortcut.clone()),
            );
        irori_ui::settings_widgets::group_panel(cx)
            .rounded(rems(1.))
            .p_3p5()
            .gap_2p5()
            .child(header)
            .when(matches!(self.scope, HudPanelScope::PerGame { .. }), |v| {
                v.child(self.render_mode_group(cx))
                    .when(self.using_user_config(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(self.display.user_config_note.clone()),
                        )
                    })
            })
            .when(
                enabled && matches!(self.scope, HudPanelScope::Global),
                |v| {
                    let system = self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig;
                    v.child(self.studio_choice(
                        t("settings.hud.source"),
                        [
                            seg_opt(
                                "hud-mode-irori",
                                "Irori".into(),
                                !system,
                                cx.listener(|this, _, w, cx| {
                                    this.set_global_mode(GlobalHudMode::IroriProfile, w, cx)
                                }),
                            ),
                            seg_opt(
                                "hud-mode-user-config",
                                t("settings.hud.source.system"),
                                system,
                                cx.listener(|this, _, w, cx| {
                                    this.set_global_mode(GlobalHudMode::MangoHudUserConfig, w, cx)
                                }),
                            ),
                        ],
                        cx,
                    ))
                    .when(system, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(self.display.user_config_note.clone()),
                        )
                    })
                },
            )
            .when(enabled && self.is_editing_profile(), |v| {
                v.when(!self.customizing, |v| v.child(self.studio_presets(cx)))
                    .child(settings)
            })
    }
    fn studio_choice(
        &self,
        label: SharedString,
        choices: [irori_ui::settings_widgets::SegmentedOption; 2],
        cx: &Context<Self>,
    ) -> Div {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(UiColors::of(cx).muted)
                    .child(label),
            )
            .child(capsule_choice(choices, false, cx))
    }
    #[cfg(target_os = "linux")]
    fn engine_row(&self, cx: &mut Context<Self>) -> Div {
        let next = self.game.use_next.unwrap_or(self.global.use_next);
        let mut row = irori_ui::settings_widgets::group_panel(cx)
            .debug_selector(|| "hud-engine-selector".into())
            .rounded(rems(1.))
            .p_3()
            .gap_2();
        if !irori_runtime::next_hud::supported() {
            return row.child("MangoHud Classic");
        }
        let choices = [false, true].map(|use_next| {
            seg_opt(
                if use_next { "hud-next" } else { "hud-classic" },
                if use_next { "Next · Beta" } else { "Classic" }.into(),
                next == use_next,
                cx.listener(move |this, _, _, cx| {
                    match this.scope {
                        HudPanelScope::Global => this.global.use_next = use_next,
                        _ => this.game.use_next = Some(use_next),
                    }
                    this.preview.update(cx, |p, cx| {
                        p.use_next = use_next;
                        cx.notify();
                    });
                    this.inline_slot = None;
                    this.inline_field = None;
                    this.open_color_slot = None;
                    this.sync_preview_and_display(cx);
                    this.persist_current(cx);
                    if use_next && this.next_manager.is_none() {
                        this.next_manager =
                            Some(cx.new(irori_ui_dialogs::next_hud::Panel::compact));
                    } else if !use_next {
                        this.next_manager = None;
                    }
                    cx.notify();
                }),
            )
        });
        row = row.child(self.studio_choice("MangoHud".into(), choices, cx));
        if next && let Some(panel) = &self.next_manager {
            let mut profile = self.active_mangohud().clone();
            profile.fps_limit = self.preview_cap(cx);
            panel.update(cx, |m, _| m.profile = Some(profile));
            row = row.child(panel.clone());
        }
        row
    }
}
mod editing;
impl HudPanel {
    fn fit_bar(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(c.primary)
                    .child(t("settings.hud.bar.overflow")),
            )
            .child(CapsuleBtn {
                icon: Some(IconName::Maximize2),
                on_click: Some(Box::new(cx.listener(|this, _, w, cx| {
                    this.edit_mangohud(w, cx, |p| {
                        if p.next_auto_wrap {
                            p.orientation = irori_settings_schema::HudOrientation::Vertical;
                            p.next_auto_wrap = false;
                        } else {
                            p.next_auto_wrap = true;
                        }
                        p.mark_custom();
                    })
                }))),
                ..CapsuleBtn::outline(
                    "hud-fit-bar",
                    t(if self.active_mangohud().next_auto_wrap {
                        "settings.hud.orientation.vertical"
                    } else {
                        "settings.hud.bar.fit"
                    }),
                )
            })
    }
    fn studio_preview(&self, edit: bool, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let expanded = self.studio_zoom;
        let zoom = CapsuleBtn {
            icon: Some(if expanded {
                IconName::Minimize
            } else {
                IconName::Maximize2
            }),
            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                this.studio_zoom = !this.studio_zoom;
                cx.notify();
            }))),
            ..CapsuleBtn::outline(
                "hud-expand-preview",
                t(if expanded {
                    "ui.settings_transfer.back"
                } else {
                    "settings.hud.preview.expand"
                }),
            )
        };
        let wash = gpui_kit::hsla(0.62, 0.42, 0.08, 0.89);
        let stage = div()
            .debug_selector(|| "hud-studio-stage".into())
            .w_full()
            .relative()
            .child(self.preview.clone())
            .child(
                div()
                    .absolute()
                    .top_3()
                    .right_3()
                    .rounded_full()
                    .bg(wash)
                    .child(zoom),
            )
            .when(self.is_editing_profile(), |v| {
                v.child(
                    div()
                        .absolute()
                        .bottom_3()
                        .left(rems(8.5))
                        .rounded_full()
                        .bg(wash)
                        .debug_selector(|| "hud-palette-trigger".into())
                        .child(
                            gpui_kit::component::button::Button::new("preview-colors")
                                .small()
                                .rounded_full()
                                .icon(IconName::Palette)
                                .tooltip(t("settings.hud.tab.appearance"))
                                .on_click(cx.listener({
                                    let open = self.palette_open;
                                    move |this, _, _, cx| {
                                        this.close_inline(cx);
                                        this.stop_color_guide(cx);
                                        this.layout_open = false;
                                        this.palette_open = !open;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_3()
                        .left(rems(11.))
                        .rounded_full()
                        .bg(wash)
                        .debug_selector(|| "hud-layout-trigger".into())
                        .child(
                            gpui_kit::component::button::Button::new("preview-layout")
                                .small()
                                .rounded_full()
                                .icon(IconName::SlidersHorizontal)
                                .tooltip(t("settings.hud.tab.layout"))
                                .on_click(cx.listener({
                                    let open = self.layout_open;
                                    move |this, _, _, cx| {
                                        this.close_inline(cx);
                                        this.stop_color_guide(cx);
                                        this.palette_open = false;
                                        this.layout_open = !open;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .when(self.palette_open || self.layout_open, |d| {
                    d.child(self.preview_popover(cx))
                })
                .when(!self.layout_open, |v| {
                    v.child(
                        h_flex()
                            .absolute()
                            .bottom_3()
                            .right_3()
                            .bg(wash)
                            .rounded_full()
                            .items_center()
                            .gap_2()
                            .px_2p5()
                            .py_1()
                            .child(div().w(rems(5.)).child(Slider::new(&self.sliders[1])))
                            .child(div().text_xs().text_color(gpui_kit::rgb(0xffffff)).child(
                                format!("{:.0}%", self.active_mangohud().font_scale * 100.),
                            )),
                    )
                })
            });

        let footer = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.hud.simulation")),
            )
            .when(self.is_editing_profile(), |v| {
                v.when(self.color_guide.is_some(), |row| {
                    row.child(
                        div()
                            .debug_selector(|| "hud-color-guide".into())
                            .text_xs()
                            .text_color(c.primary)
                            .child(t("settings.hud.palette.guide")),
                    )
                })
                .when(!self.preview_used && self.color_guide.is_none(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("settings.hud.interact")),
                    )
                })
                .when_some(self.undo_metric(cx), |v, btn| {
                    v.child(div().debug_selector(|| "hud-undo".into()).child(btn))
                })
            })
            .when(!edit && self.is_editing_profile(), |v| {
                v.child(CapsuleBtn {
                    icon: Some(IconName::Plus),
                    on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.close_inline(cx);
                        this.set_tab_by_id("metrics", cx)
                    }))),
                    ..CapsuleBtn::outline("hud-add-metric", t("settings.hud.tab.metrics"))
                })
            });
        v_flex()
            .w_full()
            .gap_2()
            .child(stage)
            .when(
                self.is_editing_profile() && self.preview.read(cx).bar_overflow(),
                |d| d.child(self.fit_bar(cx)),
            )
            .child(footer)
            .when(self.is_editing_profile(), |v| {
                v.child(self.order_controls(cx))
            })
            .when(edit && self.inline_slot.is_none(), |v| {
                v.child(self.render_hardware_section(cx))
            })
    }
    pub(super) fn render_bound_studio(
        &self,
        form: irori_ui::hooks::tuning::FrameRateBinding,
        notices: Vec<AnyElement>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edit = self.customizing && self.is_editing_profile();
        let scope = match &self.scope {
            HudPanelScope::Global => t("settings.hud.scope.all_games"),
            HudPanelScope::PerGame { id, .. } => irori_ui::models(cx)
                .library
                .read(cx)
                .snapshot
                .get(id)
                .map(|g| SharedString::from(g.title.clone()))
                .unwrap_or_else(|| id.key().into()),
        };
        let mut right = v_flex().w_full().gap_3().child(self.monitoring_card(cx));
        #[cfg(target_os = "linux")]
        if !edit && (self.is_editing_profile() || self.using_user_config()) {
            if !form.gamescope(cx) {
                right = right.child(self.engine_row(cx));
            } else if self.monitoring_enabled() {
                let target = form.clone();
                right = right.child(
                    h_flex()
                        .debug_selector(|| "hud-gamescope-notice".into())
                        .gap_2()
                        .items_center()
                        .rounded_lg()
                        .p_2()
                        .bg(UiColors::of(cx).primary.opacity(0.08))
                        .child(
                            div()
                                .flex_1()
                                .text_xs()
                                .child(t("settings.frame_rate.gamescope_hud")),
                        )
                        .child(CapsuleBtn {
                            on_click: Some(Box::new(cx.listener(move |_, _, _, cx| {
                                target.open_gamescope(cx);
                            }))),
                            ..CapsuleBtn::outline(
                                "hud-gamescope-settings",
                                t("settings.group.gamescope"),
                            )
                        }),
                );
            }
        }
        if edit {
            if self.inline_slot.is_none() {
                right = right.child(self.render_metrics_tab(false, cx));
                right = right
                    .child(irori_ui::settings_widgets::disclosure_row(
                        "hud-extra-controls",
                        Some(IconName::Settings),
                        t("settings.section.advanced"),
                        None,
                        self.extra_controls,
                        cx,
                        cx.listener(|this, _, _, cx| {
                            this.extra_controls = !this.extra_controls;
                            cx.notify();
                        }),
                    ))
                    .when(self.extra_controls, |d| {
                        d.child(self.render_extra_controls(cx))
                    });
            }
        } else {
            right = right.child(form.render(w, cx));
        }
        if !edit {
            let steam = self.render_steam_launch_bar(cx);
            let opengl = self.render_opengl_section(cx);
            let dxvk = self.dxvk_counter(cx);
            if steam.is_some() || opengl.is_some() || dxvk.is_some() {
                right = right
                    .child(irori_ui::settings_widgets::disclosure_row(
                        "hud-options",
                        Some(IconName::SlidersHorizontal),
                        t("settings.game.section.wine"),
                        None,
                        self.studio_options,
                        cx,
                        cx.listener(|this, _, _, cx| {
                            this.studio_options = !this.studio_options;
                            cx.notify();
                        }),
                    ))
                    .when(self.studio_options, |v| {
                        v.children(steam).children(opengl).children(dxvk)
                    });
            }
        }
        if let Some(slot) = self.inline_slot {
            right = v_flex()
                .w_full()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_inline(cx)))
                .child(self.inline_editor(slot, cx));
        }
        let left = self.studio_preview(edit, cx);
        let root = v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(UiColors::of(cx).muted)
                    .truncate()
                    .child(scope),
            )
            .children(notices);
        let width = irori_ui::style::visible_size(w).width / w.rem_size();
        if width < 73. || self.studio_zoom {
            return self.render_single_column_scroll(root.child(left).child(right), None);
        }
        let columns = h_flex().w_full().items_start().min_h_0().gap_4();
        let controls = div().w(relative(0.414)).min_w(rems(26.)).flex_shrink_0();
        if self.pinned_preview {
            root.h_full()
                .min_h_0()
                .child(
                    columns
                        .flex_1()
                        .child(
                            div()
                                .id("hud-studio-left")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scrollbar()
                                .child(left),
                        )
                        .child(
                            // Scrollable retains the requested width on its content too.
                            // Apply the split once, outside the full-width scroll area.
                            controls.h_full().child(
                                div()
                                    .id("hud-panel-scroll")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .child(right.pb_8()),
                            ),
                        ),
                )
                .into_any_element()
        } else {
            root.child(
                columns
                    .child(div().flex_1().min_w_0().child(left))
                    .child(controls.child(right)),
            )
            .into_any_element()
        }
    }
}
