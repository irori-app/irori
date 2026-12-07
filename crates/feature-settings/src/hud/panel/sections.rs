use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div, px,
};
use irori_core::{FpsLimitMethod, GameHudMode, GlobalHudMode, HudPreset, HudVsync};
use irori_ui::components::{CapsuleTab, CapsuleTabs};

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, field_row, group_heading,
    group_panel, muted,
};

use super::helpers::{
    FPS_PRESETS, choice_button, info_button, metric_switch_row, render_divided_group,
};
use super::position_grid::render_metal_position_grid;
use super::{HudPanel, HudPanelScope, HudTab};

impl HudPanel {
    fn render_mode_group(&self, _id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        match &self.scope {
            HudPanelScope::Global => {
                let on = self.global_on();
                capsule_choice(
                    [
                        SegmentedOption {
                            id: ElementId::Name("hud-mode-off".into()),
                            debug_id: "hud-mode-off".into(),
                            label: self.labels.mode_off.clone(),
                            tooltip: None,
                            selected: !on,
                            on_click: Box::new(cx.listener(|this, _, window, cx| {
                                this.set_global_mode(GlobalHudMode::Off, window, cx);
                            })),
                        },
                        SegmentedOption {
                            id: ElementId::Name("hud-mode-irori".into()),
                            debug_id: "hud-mode-irori".into(),
                            label: self.labels.mode_irori_profile.clone(),
                            tooltip: None,
                            selected: on,
                            on_click: Box::new(cx.listener(|this, _, window, cx| {
                                this.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
                            })),
                        },
                    ],
                    false,
                    cx,
                )
            }
            HudPanelScope::PerGame { .. } => {
                let current = self.game.mode;
                capsule_choice(
                    [
                        SegmentedOption {
                            id: ElementId::Name("hud-game-mode-inherit".into()),
                            debug_id: "hud-game-mode-inherit".into(),
                            label: self.labels.mode_inherit_global.clone(),
                            tooltip: None,
                            selected: current == GameHudMode::InheritGlobal,
                            on_click: Box::new(cx.listener(|this, _, window, cx| {
                                this.set_game_mode(GameHudMode::InheritGlobal, window, cx);
                            })),
                        },
                        SegmentedOption {
                            id: ElementId::Name("hud-game-mode-custom".into()),
                            debug_id: "hud-game-mode-custom".into(),
                            label: self.labels.mode_custom.clone(),
                            tooltip: None,
                            selected: current == GameHudMode::Custom,
                            on_click: Box::new(cx.listener(|this, _, window, cx| {
                                this.set_game_mode(GameHudMode::Custom, window, cx);
                            })),
                        },
                        SegmentedOption {
                            id: ElementId::Name("hud-game-mode-disabled".into()),
                            debug_id: "hud-game-mode-disabled".into(),
                            label: self.labels.mode_disabled.clone(),
                            tooltip: None,
                            selected: current == GameHudMode::Disabled,
                            on_click: Box::new(cx.listener(|this, _, window, cx| {
                                this.set_game_mode(GameHudMode::Disabled, window, cx);
                            })),
                        },
                    ],
                    false,
                    cx,
                )
            }
        }
    }

    pub(super) fn render_mode_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let border = cx.theme().border;
        let mode_control = self.render_mode_group("hud-mode-section-group", cx);

        let help = match &self.scope {
            HudPanelScope::Global => self.labels.mode_global_help.clone(),
            HudPanelScope::PerGame { .. } => self.labels.mode_game_help.clone(),
        };

        let mut panel = group_panel(cx).child(field_row(
            RowState {
                label: self.labels.mode_label.clone(),
                help,
                stacked: true,
                ..Default::default()
            },
            mode_control,
            cx,
        ));

        let status_note: Option<SharedString> = match &self.scope {
            HudPanelScope::Global if self.global_on() => None,
            HudPanelScope::Global => Some(self.labels.mode_off_note.clone()),
            HudPanelScope::PerGame { .. } => match self.game.mode {
                GameHudMode::InheritGlobal => Some(self.display.inherit_summary.clone()),
                GameHudMode::Disabled => Some(self.labels.mode_disabled_note.clone()),
                GameHudMode::Custom => None,
            },
        };

        if let Some(note) = status_note {
            panel = panel.child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3()
                    .child(muted(note, cx)),
            );
        }

        if matches!(self.scope, HudPanelScope::PerGame { .. })
            && self.game.mode == GameHudMode::Custom
        {
            let restore_btn = Button::new("hud-restore-from-global")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(self.labels.restore_from_global.clone())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restore_game_from_global(window, cx);
                }))
                .into_any_element();
            panel = panel.child(div().border_t_1().border_color(border).child(field_row(
                RowState {
                    label: self.labels.restore_from_global.clone(),
                    help: self.labels.restore_from_global_help.clone(),
                    ..Default::default()
                },
                restore_btn,
                cx,
            )));
        }

        v_flex()
            .w_full()
            .child(group_heading(self.labels.group_mode.clone(), cx))
            .child(panel)
            .into_any_element()
    }

    pub(super) fn render_top_quick_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let (border, muted_fg, primary, primary_fg) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.muted_foreground,
                theme.primary,
                theme.primary_foreground,
            )
        };
        let p = self.active_mangohud();

        // Row 1: Mode segmented ButtonGroup (+ inline Restore button when PerGame::Custom)
        let mode_group = self.render_mode_group("hud-mode-quick-group", cx);
        let inheriting_per_game = matches!(self.scope, HudPanelScope::PerGame { .. })
            && self.game.mode == GameHudMode::InheritGlobal;
        let mode_row = v_flex()
            .w_full()
            .gap_1p5()
            .px_4()
            .py_2p5()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(self.labels.mode_label.clone()),
                                    )
                                    .child(info_button(
                                        "hud-mode-info",
                                        match &self.scope {
                                            HudPanelScope::Global => {
                                                self.labels.mode_global_help.clone()
                                            }
                                            HudPanelScope::PerGame { .. } => {
                                                self.labels.mode_game_help.clone()
                                            }
                                        },
                                    )),
                            )
                            .child(mode_group),
                    )
                    .when(matches!(self.scope, HudPanelScope::Global), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(self.labels.mode_global_per_game_hint.clone()),
                        )
                    })
                    .when(
                        matches!(self.scope, HudPanelScope::PerGame { .. })
                            && self.game.mode == GameHudMode::Custom,
                        |row| {
                            row.child(
                                Button::new("hud-restore-from-global")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .tooltip(self.labels.restore_from_global_help.clone())
                                    .label(self.labels.restore_from_global.clone())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.restore_game_from_global(window, cx);
                                    })),
                            )
                        },
                    ),
            )
            .when(inheriting_per_game, |col| {
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_x_1()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(self.display.inherit_summary.clone())
                        .child(self.labels.mode_inherit_edit_hint.clone()),
                )
            });

        // Row 2: 6 Quick Presets with semantic Lucide icons + saved-slot indicator dot
        let current_preset = p.preset;
        let has_custom_v = p.has_custom_preset();
        let has_custom_h = p.has_custom_horizontal_preset();
        let preset_btn = |id: &'static str,
                          icon: IconName,
                          label: SharedString,
                          preset: HudPreset,
                          saved_dot: bool,
                          cx: &mut Context<Self>| {
            let active = current_preset == preset;
            let dot_color = if active { primary_fg } else { primary };
            let btn = if active {
                Button::new(id).primary()
            } else {
                Button::new(id).outline()
            };
            btn.small()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .icon(icon)
                .label(label)
                .when(saved_dot, |b| {
                    b.child(div().size(px(6.)).rounded_full().bg(dot_color))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.apply_preset(preset));
                }))
        };

        let preset_buttons = h_flex()
            .flex_wrap()
            .gap_1()
            .child(preset_btn(
                "hud-preset-minimal",
                IconName::Gauge,
                self.labels.preset_minimal_fps.clone(),
                HudPreset::MinimalFps,
                false,
                cx,
            ))
            .child(preset_btn(
                "hud-preset-horizontal",
                IconName::PanelTop,
                self.labels.preset_horizontal_compact.clone(),
                HudPreset::HorizontalCompact,
                false,
                cx,
            ))
            .child(preset_btn(
                "hud-preset-balanced",
                IconName::Gamepad2,
                self.labels.preset_balanced_gaming.clone(),
                HudPreset::BalancedGaming,
                false,
                cx,
            ))
            .child(preset_btn(
                "hud-preset-full",
                IconName::Activity,
                self.labels.preset_full_diagnostics.clone(),
                HudPreset::FullDiagnostics,
                false,
                cx,
            ))
            .child(preset_btn(
                "hud-preset-custom",
                IconName::SlidersVertical,
                self.labels.preset_custom.clone(),
                HudPreset::Custom,
                has_custom_v,
                cx,
            ))
            .child(preset_btn(
                "hud-preset-custom-horizontal",
                IconName::SlidersHorizontal,
                self.labels.preset_custom_horizontal.clone(),
                HudPreset::CustomHorizontal,
                has_custom_h,
                cx,
            ));

        let preset_section = v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(self.labels.presets_label.clone()),
                            )
                            .child(info_button(
                                "hud-preset-info",
                                self.labels.presets_help.clone(),
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.display.in_cycle_summary.clone()),
                    ),
            )
            .child(preset_buttons);

        // Row 3: FPS limit values alongside always-visible Frame pacing (Late / Early).
        let mut fps_values = h_flex()
            .flex_wrap()
            .gap_1p5()
            .items_center()
            .child(choice_button(
                "hud-fps-off",
                self.labels.fps_limit_off.clone(),
                p.fps_limit.is_none(),
                cx.listener(|this, _, window, cx| {
                    this.fps_limit_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    this.edit_mangohud(window, cx, |p| p.fps_limit = None);
                }),
            ));
        for (cap, id, text) in FPS_PRESETS {
            fps_values = fps_values.child(choice_button(
                id,
                SharedString::new_static(text),
                p.fps_limit == Some(cap),
                cx.listener(move |this, _, window, cx| {
                    this.fps_limit_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    this.edit_mangohud(window, cx, |p| p.fps_limit = Some(cap));
                }),
            ));
        }
        fps_values = fps_values.child(Input::new(&self.fps_limit_input).small().w_20());

        let fps_method_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("hud-fps-method-late".into()),
                    debug_id: "hud-fps-method-late".into(),
                    label: self.labels.fps_limit_method_late_short.clone(),
                    tooltip: Some(self.labels.fps_limit_method_late.clone()),
                    selected: p.fps_limit_method == FpsLimitMethod::Late,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.fps_limit_method = FpsLimitMethod::Late;
                        });
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("hud-fps-method-early".into()),
                    debug_id: "hud-fps-method-early".into(),
                    label: self.labels.fps_limit_method_early_short.clone(),
                    tooltip: Some(self.labels.fps_limit_method_early.clone()),
                    selected: p.fps_limit_method == FpsLimitMethod::Early,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.fps_limit_method = FpsLimitMethod::Early;
                        });
                    })),
                },
            ],
            false,
            cx,
        );

        let fps_section = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap_x_6()
            .gap_y_2()
            .px_4()
            .py_2p5()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(self.labels.fps_limit_label.clone()),
                            )
                            .child(info_button(
                                "hud-fps-info",
                                self.labels.fps_limit_help.clone(),
                            )),
                    )
                    .child(fps_values),
            )
            .child(
                v_flex()
                    .items_end()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(self.labels.fps_limit_method_pacing.clone()),
                            )
                            .child(info_button(
                                "hud-fps-method-info",
                                self.labels.fps_limit_method_help.clone(),
                            )),
                    )
                    .child(fps_method_group),
            );

        let vsync_section = v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_1p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(self.labels.vsync_label.clone()),
                    )
                    .child(info_button(
                        "hud-vsync-info",
                        self.labels.vsync_help.clone(),
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .child(choice_button(
                        "hud-vsync-default",
                        self.labels.vsync_default.clone(),
                        p.vsync == HudVsync::Default,
                        cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.vsync = HudVsync::Default);
                        }),
                    ))
                    .child(choice_button(
                        "hud-vsync-off",
                        self.labels.vsync_off.clone(),
                        p.vsync == HudVsync::Off,
                        cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.vsync = HudVsync::Off);
                        }),
                    ))
                    .child(choice_button(
                        "hud-vsync-mailbox",
                        self.labels.vsync_mailbox.clone(),
                        p.vsync == HudVsync::Mailbox,
                        cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.vsync = HudVsync::Mailbox);
                        }),
                    ))
                    .child(choice_button(
                        "hud-vsync-adaptive",
                        self.labels.vsync_adaptive.clone(),
                        p.vsync == HudVsync::Adaptive,
                        cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.vsync = HudVsync::Adaptive);
                        }),
                    ))
                    .child(choice_button(
                        "hud-vsync-on",
                        self.labels.vsync_on.clone(),
                        p.vsync == HudVsync::On,
                        cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.vsync = HudVsync::On);
                        }),
                    )),
            );

        group_panel(cx)
            .child(mode_row)
            .child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(preset_section),
            )
            .child(div().border_t_1().border_color(border).child(fps_section))
            .child(div().border_t_1().border_color(border).child(vsync_section))
            .into_any_element()
    }

    pub(super) fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = match self.active_tab {
            HudTab::Metrics => 0,
            HudTab::Layout => 1,
            HudTab::Appearance => 2,
        };
        div()
            .w_full()
            .pt_1()
            .child(
                CapsuleTabs::new("hud-tabs")
                    .selected_index(selected)
                    .child(
                        CapsuleTab::new(self.labels.tab_metrics.clone()).icon(IconName::Activity),
                    )
                    .child(
                        CapsuleTab::new(self.labels.tab_layout.clone())
                            .icon(IconName::LayoutDashboard),
                    )
                    .child(
                        CapsuleTab::new(self.labels.tab_appearance.clone()).icon(IconName::Palette),
                    )
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        let next = match ix {
                            1 => HudTab::Layout,
                            2 => HudTab::Appearance,
                            _ => HudTab::Metrics,
                        };
                        if next != HudTab::Appearance {
                            this.open_color_slot = None;
                        }
                        this.active_tab = next;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_opengl_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.show_opengl_compat() {
            return None;
        }
        if self.game.mode == GameHudMode::Disabled {
            return None;
        }
        let border = cx.theme().border;
        let p = self.active_mangohud();
        let wrapper_enabled = p.uses_opengl_wrapper();

        let rows = [
            metric_switch_row(
                "hud-opengl-wrapper",
                self.labels.opengl_wrapper_label.clone(),
                self.labels.opengl_wrapper_help.clone(),
                wrapper_enabled,
                cx.listener(|this, on: &bool, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.disable_opengl_wrapper = !*on);
                }),
                cx,
            ),
            field_row(
                RowState {
                    label: self.labels.mangohud_dlsym_label.clone(),
                    help: self.labels.mangohud_dlsym_help.clone(),
                    ..Default::default()
                },
                Switch::new("hud-mangohud-dlsym")
                    .checked(p.mangohud_dlsym)
                    .disabled(!wrapper_enabled)
                    .accessibility_label(self.labels.mangohud_dlsym_label.clone())
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.edit_mangohud(window, cx, |p| p.mangohud_dlsym = *on);
                    }))
                    .into_any_element(),
                cx,
            ),
        ];

        Some(render_divided_group(
            self.labels.group_opengl.clone(),
            rows,
            border,
            cx,
        ))
    }

    pub(super) fn render_metal_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let border = cx.theme().border;
        let current = self.active_metal().alignment;
        let weak = cx.entity().downgrade();
        let grid = render_metal_position_grid(
            current,
            &self.labels.position_labels,
            move |align, _, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.edit_metal(cx, |m| m.alignment = align);
                });
            },
            cx,
        );

        let mut panel = group_panel(cx);
        if self.is_editing_profile() {
            panel = panel.child(field_row(
                RowState {
                    label: self.labels.metal_alignment_label.clone(),
                    help: self.labels.metal_alignment_help.clone(),
                    stacked: true,
                    ..Default::default()
                },
                grid,
                cx,
            ));
            panel = panel.child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3()
                    .child(muted(self.labels.metal_note.clone(), cx)),
            );
        } else {
            panel = panel.child(
                div()
                    .px_4()
                    .py_3()
                    .child(muted(self.labels.metal_note.clone(), cx)),
            );
        }

        v_flex()
            .w_full()
            .child(group_heading(self.labels.group_metal.clone(), cx))
            .child(panel)
            .into_any_element()
    }
}
