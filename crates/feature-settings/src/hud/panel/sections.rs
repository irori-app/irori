use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_core::{GameHudMode, GlobalHudMode, HudBackend, HudPreset};
use irori_ui::components::{CapsuleTab, CapsuleTabs};

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, field_row, group_heading,
    group_panel, muted,
};

use super::helpers::{active_accent_variant, info_button, render_divided_group};
use super::position_grid::render_metal_position_grid;
use super::{HudPanel, HudPanelScope, HudTab};

impl HudPanel {
    fn render_mode_group(&self, _id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        match &self.scope {
            HudPanelScope::Global => {
                let current = self.effective_global_mode();
                let irori_label = if self.backend == HudBackend::MangoHud {
                    self.labels.mode_irori_profile_linux.clone()
                } else {
                    self.labels.mode_irori_profile.clone()
                };
                let mut options = vec![
                    SegmentedOption {
                        id: ElementId::Name("hud-mode-off".into()),
                        debug_id: "hud-mode-off".into(),
                        label: self.labels.mode_off.clone(),
                        tooltip: None,
                        selected: current == GlobalHudMode::Off,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.set_global_mode(GlobalHudMode::Off, window, cx);
                        })),
                    },
                    SegmentedOption {
                        id: ElementId::Name("hud-mode-irori".into()),
                        debug_id: "hud-mode-irori".into(),
                        label: irori_label,
                        tooltip: None,
                        selected: current == GlobalHudMode::IroriProfile,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.set_global_mode(GlobalHudMode::IroriProfile, window, cx);
                        })),
                    },
                ];
                if self.backend == HudBackend::MangoHud {
                    options.push(SegmentedOption {
                        id: ElementId::Name("hud-mode-user-config".into()),
                        debug_id: "hud-mode-user-config".into(),
                        label: self.labels.mode_user_config.clone(),
                        tooltip: None,
                        selected: current == GlobalHudMode::MangoHudUserConfig,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.set_global_mode(GlobalHudMode::MangoHudUserConfig, window, cx);
                        })),
                    });
                }
                capsule_choice(options, false, cx)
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

    fn global_hud_changed_highlight(&self, cx: &App) -> bool {
        if !matches!(self.scope, HudPanelScope::Global) {
            return false;
        }
        let app = irori_ui::models(cx).settings.read(cx).app.clone();
        app.ui.highlight_changed_settings && crate::changed_defaults::hud_changed(&app)
    }

    pub(super) fn render_mode_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let border = irori_ui::surface::hairline_color(cx);
        let mode_control = self.render_mode_group("hud-mode-section-group", cx);
        let changed = self.global_hud_changed_highlight(cx);

        let tip = match &self.scope {
            HudPanelScope::Global => self.labels.mode_global_help.clone(),
            HudPanelScope::PerGame { .. } => self.labels.mode_game_help.clone(),
        };

        let mut panel = group_panel(cx).child(field_row(
            RowState {
                label: self.labels.mode_label.clone(),
                tooltip: Some((SharedString::new_static("hud-mode-help"), tip)),
                changed_from_default: changed,
                ..Default::default()
            },
            mode_control,
            cx,
        ));

        let mut status_notes: Vec<SharedString> = Vec::new();
        match &self.scope {
            HudPanelScope::Global => match self.effective_global_mode() {
                GlobalHudMode::IroriProfile => {}
                GlobalHudMode::MangoHudUserConfig => {
                    status_notes.push(self.display.user_config_note.clone());
                }
                GlobalHudMode::Off => {
                    if self.backend == HudBackend::Rtss {
                        status_notes.push(irori_ui::i18n::t("settings.hud.mode.off_note_rtss"));
                    } else {
                        status_notes.push(self.labels.mode_off_note.clone());
                    }
                }
            },
            HudPanelScope::PerGame { .. } => match self.game.mode {
                GameHudMode::InheritGlobal => {
                    status_notes.push(self.display.inherit_summary.clone());
                    if self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig {
                        status_notes.push(self.display.user_config_note.clone());
                    }
                }
                GameHudMode::Disabled => {
                    status_notes.push(self.labels.mode_disabled_note.clone());
                }
                GameHudMode::Custom => {}
            },
        }

        if !status_notes.is_empty() {
            panel = panel.child(
                v_flex()
                    .gap_1()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3()
                    .children(status_notes.into_iter().map(|note| muted(note, cx))),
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
        let (border, muted_fg, primary, warning, radius) = {
            let theme = cx.theme();
            (
                irori_ui::surface::hairline_color(cx),
                theme.muted_foreground,
                theme.primary,
                theme.warning,
                theme.radius,
            )
        };
        let p = self.active_mangohud();
        let global_changed = self.global_hud_changed_highlight(cx);

        // Row 1: Header with HUD mode + (i) + right-aligned action, then full-width capsule rail
        let mode_group = self.render_mode_group("hud-mode-quick-group", cx);
        let inheriting_per_game = matches!(self.scope, HudPanelScope::PerGame { .. })
            && self.game.mode == GameHudMode::InheritGlobal;
        let mode_row = v_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .when(global_changed, |d| {
                d.rounded(radius)
                    .bg(warning.opacity(0.08))
                    .border_1()
                    .border_color(warning.opacity(0.55))
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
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
                                    .child(self.labels.mode_label.clone()),
                            )
                            .child(info_button(
                                "hud-mode-info",
                                match &self.scope {
                                    HudPanelScope::Global => self.labels.mode_global_help.clone(),
                                    HudPanelScope::PerGame { .. } => {
                                        self.labels.mode_game_help.clone()
                                    }
                                },
                            )),
                    )
                    .child({
                        let gs = match &self.scope {
                            HudPanelScope::PerGame { id, .. } => {
                                irori_ui::backend(cx).settings.game(id)
                            }
                            HudPanelScope::Global => {
                                irori_ui::backend(cx).settings.app().game.clone()
                            }
                        };
                        let fps_cap = if gs.enable_dxvk_fps_limit {
                            irori_runtime::frame_limit::parse_fps(&gs.dxvk_fps_cap)
                        } else {
                            None
                        };
                        let cap_label = match fps_cap {
                            Some(fps) => irori_ui::i18n::t_args(
                                "settings.hud.fps_cap_on",
                                &[("fps", &fps.to_string())],
                            ),
                            None => irori_ui::i18n::t("settings.hud.fps_cap_off"),
                        };
                        let cap_tip = irori_ui::i18n::t("settings.hud.fps_cap_tip");
                        let restore_btn = (matches!(self.scope, HudPanelScope::PerGame { .. })
                            && self.game.mode == GameHudMode::Custom)
                            .then(|| {
                                Button::new("hud-restore-from-global")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .tooltip(self.labels.restore_from_global_help.clone())
                                    .label(self.labels.restore_from_global.clone())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.restore_game_from_global(window, cx);
                                    }))
                            });
                        let fps_cap_shortcut = (self.backend != HudBackend::Rtss).then(|| {
                            Button::new("hud-fps-cap-shortcut")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Gauge)
                                .label(cap_label)
                                .tooltip(cap_tip)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(super::OpenFpsCap);
                                }))
                        });
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(fps_cap_shortcut)
                            .children(restore_btn)
                    }),
            )
            .child(mode_group)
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
            let btn = if active {
                Button::new(id)
                    .custom(active_accent_variant(cx))
                    .border_1()
                    .border_color(primary)
                    .selected(true)
            } else {
                Button::new(id).outline()
            };
            btn.small()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .icon(icon)
                .label(label)
                .when(saved_dot, |b| {
                    b.child(div().size(rems(0.35)).rounded_full().bg(primary))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.apply_preset(preset));
                }))
        };

        let preset_buttons = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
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

        let shortcut_row = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(self.labels.toggle_hud_label.clone()),
                    )
                    .child(info_button(
                        "hud-quick-shortcut-info",
                        self.labels.toggle_hud_help.clone(),
                    )),
            )
            .child(self.quick_shortcut.clone());

        group_panel(cx)
            .child(mode_row)
            .child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(preset_section),
            )
            .child(div().border_t_1().border_color(border).child(shortcut_row))
            .into_any_element()
    }

    pub(super) fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, mono_font) = {
            let t = cx.theme();
            (t.muted_foreground, t.mono_font_family.clone())
        };
        let show_rtss_tab =
            self.backend == HudBackend::Rtss && matches!(self.scope, HudPanelScope::Global);
        let selected = match self.active_tab {
            HudTab::Metrics => 0,
            HudTab::Layout => 1,
            HudTab::Appearance => 2,
            HudTab::Rtss if show_rtss_tab => 3,
            HudTab::Rtss => 0,
        };
        let mut tabs = CapsuleTabs::new("hud-tabs")
            .selected_index(selected)
            .child(CapsuleTab::new(self.labels.tab_metrics.clone()).icon(IconName::Activity))
            .child(CapsuleTab::new(self.labels.tab_layout.clone()).icon(IconName::LayoutDashboard))
            .child(CapsuleTab::new(self.labels.tab_appearance.clone()).icon(IconName::Palette));
        if show_rtss_tab {
            tabs = tabs.child(
                CapsuleTab::new(irori_ui::i18n::t("settings.hud.tab.rtss")).icon(IconName::Wrench),
            );
        }
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .child(tabs.on_click(cx.listener(move |this, ix: &usize, _, cx| {
                let next = match ix {
                    1 => HudTab::Layout,
                    2 => HudTab::Appearance,
                    3 if show_rtss_tab => HudTab::Rtss,
                    _ => HudTab::Metrics,
                };
                if next != HudTab::Appearance {
                    this.open_color_slot = None;
                }
                this.active_tab = next;
                cx.notify();
            })))
            .when(self.active_tab == HudTab::Metrics, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .px_1()
                        .text_xs()
                        .font_family(mono_font)
                        .text_color(muted_fg)
                        .child(self.display.metrics_total_active.clone()),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_opengl_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.show_opengl_compat() || !self.is_editing_profile() {
            return None;
        }
        if self.game.mode == GameHudMode::Disabled {
            return None;
        }
        let border = irori_ui::surface::hairline_color(cx);
        let p = self.active_mangohud();
        let wrapper_enabled = p.uses_opengl_wrapper();

        let rows = [
            field_row(
                RowState {
                    label: self.labels.opengl_wrapper_label.clone(),
                    tooltip: Some((
                        SharedString::new_static("hud-opengl-wrapper-help"),
                        self.labels.opengl_wrapper_help.clone(),
                    )),
                    ..Default::default()
                },
                Switch::new("hud-opengl-wrapper")
                    .checked(wrapper_enabled)
                    .accessibility_label(self.labels.opengl_wrapper_label.clone())
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.edit_mangohud(window, cx, |p| p.disable_opengl_wrapper = !*on);
                    }))
                    .into_any_element(),
                cx,
            ),
            field_row(
                RowState {
                    label: self.labels.mangohud_dlsym_label.clone(),
                    tooltip: Some((
                        SharedString::new_static("hud-mangohud-dlsym-help"),
                        self.labels.mangohud_dlsym_help.clone(),
                    )),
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
        let border = irori_ui::surface::hairline_color(cx);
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
