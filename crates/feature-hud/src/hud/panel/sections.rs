use gpui_kit::InteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
    rems,
};
use irori_core::{GameHudMode, GlobalHudMode, HudBackend, HudPreset};
use irori_ui::components::{
    CAPSULE_RADIUS, CapsuleBtn, CapsuleTab, CapsuleTabs, SectionCard, SettingRow,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::perf::{game_hud_overridden, hud_changed};
use irori_ui::settings_widgets::{capsule_choice, muted};
use irori_ui::theme::UiColors;

use crate::hud::preview::preset_name;

use super::helpers::{active_accent_variant, info_button, metric_switch_row, seg_opt};
use super::position_grid::render_metal_position_grid;
use super::{HudPanel, HudPanelScope, HudTab};

pub(super) const PRESET_SPECS: [(&str, IconName, HudPreset); 6] = [
    ("hud-preset-minimal", IconName::Gauge, HudPreset::MinimalFps),
    (
        "hud-preset-horizontal",
        IconName::PanelTop,
        HudPreset::HorizontalCompact,
    ),
    (
        "hud-preset-balanced",
        IconName::Gamepad2,
        HudPreset::BalancedGaming,
    ),
    (
        "hud-preset-full",
        IconName::Activity,
        HudPreset::FullDiagnostics,
    ),
    (
        "hud-preset-custom",
        IconName::SlidersVertical,
        HudPreset::Custom,
    ),
    (
        "hud-preset-custom-horizontal",
        IconName::SlidersHorizontal,
        HudPreset::CustomHorizontal,
    ),
];

impl HudPanel {
    fn is_custom_per_game(&self) -> bool {
        matches!(self.scope, HudPanelScope::PerGame { .. }) && self.game.mode == GameHudMode::Custom
    }

    fn restore_from_global_btn(&self, compact: bool, cx: &mut Context<Self>) -> CapsuleBtn {
        let lbl = t("settings.hud.restore_from_global");
        let base = if compact {
            CapsuleBtn::ghost("hud-restore-from-global", lbl)
        } else {
            CapsuleBtn::outline("hud-restore-from-global", lbl)
        };
        CapsuleBtn {
            size: if compact { Size::XSmall } else { base.size },
            icon: Some(IconName::RotateCcw),
            tooltip: compact.then(|| t("settings.hud.restore_from_global_help")),
            on_click: Some(Box::new(
                cx.listener(|this, _, w, cx| this.restore_game_from_global(w, cx)),
            )),
            ..base
        }
    }

    fn mode_help(&self) -> SharedString {
        t(match &self.scope {
            HudPanelScope::Global => "settings.hud.mode.global_help",
            HudPanelScope::PerGame { .. } => "settings.hud.mode.game_help",
        })
    }

    pub(super) fn render_mode_group(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.scope {
            HudPanelScope::Global => {
                let cur = self.effective_global_mode();
                let irori_key = if self.backend == HudBackend::MangoHud {
                    "settings.hud.mode.irori_profile_linux"
                } else {
                    "settings.hud.mode.irori_profile"
                };
                let mut entries = vec![
                    ("hud-mode-off", "settings.hud.mode.off", GlobalHudMode::Off),
                    ("hud-mode-irori", irori_key, GlobalHudMode::IroriProfile),
                ];
                if self.backend == HudBackend::MangoHud {
                    entries.push((
                        "hud-mode-user-config",
                        "settings.hud.mode.user_config",
                        GlobalHudMode::MangoHudUserConfig,
                    ));
                }
                capsule_choice(
                    entries.into_iter().map(|(id, key, mode)| {
                        seg_opt(
                            id,
                            t(key),
                            cur == mode,
                            cx.listener(move |this, _, w, cx| this.set_global_mode(mode, w, cx)),
                        )
                    }),
                    false,
                    cx,
                )
            }
            HudPanelScope::PerGame { .. } => {
                let cur = self.game.mode;
                let mut entries = vec![
                    (
                        "hud-game-mode-inherit",
                        "settings.hud.mode.inherit_global",
                        GameHudMode::InheritGlobal,
                    ),
                    (
                        "hud-game-mode-custom",
                        "settings.hud.mode.custom",
                        GameHudMode::Custom,
                    ),
                ];
                if self.backend == HudBackend::MangoHud {
                    entries.push((
                        "hud-game-mode-user-config",
                        "settings.hud.mode.user_config",
                        GameHudMode::MangoHudUserConfig,
                    ));
                }
                entries.push((
                    "hud-game-mode-disabled",
                    "settings.hud.mode.disabled",
                    GameHudMode::Disabled,
                ));
                capsule_choice(
                    entries.into_iter().map(|(id, key, mode)| {
                        seg_opt(
                            id,
                            t(key),
                            cur == mode,
                            cx.listener(move |this, _, w, cx| this.set_game_mode(mode, w, cx)),
                        )
                    }),
                    false,
                    cx,
                )
            }
        }
    }

    fn hud_changed_highlight(&self, cx: &App) -> bool {
        let app = irori_ui::models(cx).settings.read(cx).app.clone();
        if !app.ui.highlight_changed_settings {
            return false;
        }
        match &self.scope {
            HudPanelScope::Global => hud_changed(&app),
            HudPanelScope::PerGame { id, .. } => {
                let overrides = irori_ui::backend(cx).settings.overrides(id);
                game_hud_overridden(&app, id.runner.clone(), &overrides)
            }
        }
    }

    pub(super) fn render_mode_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut mode_row =
            SettingRow::new(t("settings.hud.mode.label"), self.render_mode_group(cx))
                .tooltip(SharedString::new_static("hud-mode-help"), self.mode_help());
        mode_row.changed_from_default = self.hud_changed_highlight(cx);

        let mut rows = vec![mode_row.into_any_element()];
        let mut notes: Vec<SharedString> = Vec::new();
        match &self.scope {
            HudPanelScope::Global => match self.effective_global_mode() {
                GlobalHudMode::IroriProfile => {}
                GlobalHudMode::MangoHudUserConfig => {
                    notes.push(self.display.user_config_note.clone())
                }
                GlobalHudMode::Off => notes.push(t(if self.backend == HudBackend::Rtss {
                    "settings.hud.mode.off_note_rtss"
                } else {
                    "settings.hud.mode.off_note"
                })),
            },
            HudPanelScope::PerGame { .. } => match self.game.mode {
                GameHudMode::InheritGlobal => {
                    notes.push(self.display.inherit_summary.clone());
                    if self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig {
                        notes.push(self.display.user_config_note.clone());
                    }
                }
                GameHudMode::MangoHudUserConfig => {
                    notes.push(self.display.user_config_note.clone());
                }
                GameHudMode::Disabled => notes.push(t("settings.hud.mode.disabled_note")),
                GameHudMode::Custom => {}
            },
        }
        if !notes.is_empty() {
            rows.push(
                v_flex()
                    .gap_1()
                    .px_4()
                    .py_3()
                    .children(notes.into_iter().map(|n| muted(n, cx)))
                    .into_any_element(),
            );
        }
        if self.is_custom_per_game() {
            rows.push(
                SettingRow::new(
                    t("settings.hud.restore_from_global"),
                    self.restore_from_global_btn(false, cx).into_any_element(),
                )
                .help(t("settings.hud.restore_from_global_help"))
                .into_any_element(),
            );
        }

        SectionCard::new()
            .title(t("settings.hud.group.mode"))
            .rows(rows)
            .into_any_element()
    }

    fn render_quick_mode_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let inheriting = matches!(self.scope, HudPanelScope::PerGame { .. })
            && self.game.mode == GameHudMode::InheritGlobal;
        let gs = match &self.scope {
            HudPanelScope::PerGame { id, .. } => irori_ui::backend(cx).settings.game(id),
            HudPanelScope::Global => irori_ui::backend(cx).settings.app().game.clone(),
        };
        let cap_label = match gs
            .enable_dxvk_fps_limit
            .then(|| irori_runtime::frame_limit::parse_fps(&gs.dxvk_fps_cap))
            .flatten()
        {
            Some(fps) => t_args("settings.hud.fps_cap_on", &[("fps", &fps.to_string())]),
            None => t("settings.hud.fps_cap_off"),
        };
        let restore_btn = self
            .is_custom_per_game()
            .then(|| self.restore_from_global_btn(true, cx));
        let fps_cap_btn =
            (self.backend != HudBackend::Rtss && self.fps_form.is_none()).then(|| CapsuleBtn {
                size: Size::XSmall,
                icon: Some(IconName::Gauge),
                tooltip: Some(t("settings.hud.fps_cap_tip")),
                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                    if let Some(cb) = &this.on_open_fps_cap {
                        cb(window, cx);
                    }
                    cx.emit(super::OpenFpsCap);
                }))),
                ..CapsuleBtn::outline("hud-fps-cap-shortcut", cap_label)
            });
        let actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(fps_cap_btn)
            .children(restore_btn);
        let header = h_flex()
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
                            .child(t("settings.hud.mode.label")),
                    )
                    .child(info_button("hud-mode-info", self.mode_help())),
            )
            .child(actions);

        v_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .when(self.hud_changed_highlight(cx), |d| {
                d.rounded(cx.theme().radius)
                    .bg(c.warning.opacity(0.08))
                    .border_1()
                    .border_color(c.warning.opacity(0.55))
            })
            .child(header)
            .child(self.render_mode_group(cx))
            .when(inheriting, |col| {
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_x_1()
                        .text_xs()
                        .text_color(c.muted)
                        .child(self.display.inherit_summary.clone())
                        .child(t("settings.hud.mode.inherit_edit_hint")),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_top_quick_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let p = self.active_mangohud();
        let (cur, has_v, has_h) = (
            p.preset,
            p.has_custom_preset(),
            p.has_custom_horizontal_preset(),
        );
        let cycle_str = p.preset_cycle().len().to_string();

        let preset_title = h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .child(t("settings.hud.presets.label")),
            )
            .child(info_button(
                "hud-preset-info",
                t("settings.hud.presets.help"),
            ));
        let cycle_note = div().text_xs().text_color(c.muted).child(t_args(
            "settings.hud.presets.in_cycle",
            &[("count", &cycle_str)],
        ));
        let preset_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(preset_title)
            .child(cycle_note);

        let preset_btns = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .children(PRESET_SPECS.map(|(id, icon, preset)| {
                let dot = matches!(
                    (preset, has_v, has_h),
                    (HudPreset::Custom, true, _) | (HudPreset::CustomHorizontal, _, true)
                );
                let active = cur == preset;
                let btn = if active {
                    Button::new(id)
                        .custom(active_accent_variant(cx))
                        .border_1()
                        .border_color(c.primary)
                        .selected(true)
                } else {
                    Button::new(id).outline()
                };
                use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
                div()
                    .id(("hud-hover", preset as usize))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.preview.update(cx, |preview, cx| {
                            preview.inspect(hovered.then_some(preset), cx)
                        });
                    }))
                    .child(
                        btn.small()
                            .compact()
                            .rounded(CAPSULE_RADIUS)
                            .icon(icon)
                            .label(preset_name(preset))
                            .when(dot, |b| {
                                b.child(div().size(rems(0.35)).rounded_full().bg(c.primary))
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.edit_mangohud(w, cx, |p| p.apply_preset(preset));
                            })),
                    )
            }));

        let preset_section = v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_1p5()
            .child(preset_header)
            .child(preset_btns)
            .into_any_element();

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
                            .child(t("settings.hud.toggle_hud.label")),
                    )
                    .child(info_button(
                        "hud-quick-shortcut-info",
                        t("settings.hud.toggle_hud.help"),
                    )),
            )
            .child(self.quick_shortcut.clone())
            .into_any_element();

        SectionCard::new()
            .rows(vec![
                self.render_quick_mode_row(cx),
                preset_section,
                shortcut_row,
            ])
            .into_any_element()
    }

    pub(super) fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let show_rtss_tab =
            self.backend == HudBackend::Rtss && matches!(self.scope, HudPanelScope::Global);
        let selected = match self.active_tab {
            HudTab::Metrics => 0,
            HudTab::Layout => 1,
            HudTab::Appearance => 2,
            HudTab::Rtss if show_rtss_tab => 3,
            HudTab::Rtss => 0,
        };
        let total = self
            .visible_counts(cx)
            .iter()
            .map(|(on, _)| *on)
            .sum::<usize>()
            .to_string();
        let mut tabs = CapsuleTabs::new("hud-tabs")
            .selected_index(selected)
            .child(CapsuleTab::new(t("settings.hud.tab.metrics")).icon(IconName::Activity))
            .child(CapsuleTab::new(t("settings.hud.tab.layout")).icon(IconName::LayoutDashboard));
        if self.fps_form.is_none() {
            tabs = tabs
                .child(CapsuleTab::new(t("settings.hud.tab.appearance")).icon(IconName::Palette));
        }
        if show_rtss_tab {
            tabs = tabs.child(CapsuleTab::new(t("settings.hud.tab.rtss")).icon(IconName::Wrench));
        }
        let tabs = tabs.on_click(cx.listener(move |this, ix: &usize, _, cx| {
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
        }));
        let count_el = (self.active_tab == HudTab::Metrics).then(|| {
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .px_1()
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(c.muted)
                .child(t_args(
                    "settings.hud.metrics.active_count",
                    &[("count", &total)],
                ))
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .child(tabs)
            .children(count_el)
            .into_any_element()
    }

    // DXVK_HUD is independent of both MangoHud and its profile mode. Leave
    // Steam launch options and native games alone: Irori isn't injecting DXVK there.
    pub(super) fn dxvk_counter(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let store = &irori_ui::backend(cx).settings;
        let (active, overridden) = match &self.scope {
            HudPanelScope::Global => (store.app().game.show_fps, false),
            HudPanelScope::PerGame {
                id,
                is_native_linux: false,
                is_steam: false,
            } if id.runner != irori_core::Runner::Launchers => (
                store.game(id).show_fps,
                store.overrides(id).is_overridden("showFps"),
            ),
            _ => return None,
        };
        let row = metric_switch_row(
            "hud-dxvk-counter",
            "hud-dxvk-tip",
            t("settings.field.show_fps.label"),
            t("settings.field.show_fps.tip"),
            active,
            false,
            cx.listener(|this, enabled: &bool, _, cx| {
                this.write_dxvk_counter(Some(*enabled), cx);
            }),
        );
        let restore = overridden.then(|| CapsuleBtn {
            icon: Some(IconName::RotateCcw),
            on_click: Some(Box::new(
                cx.listener(|this, _, _, cx| this.write_dxvk_counter(None, cx)),
            )),
            ..CapsuleBtn::outline("hud-dxvk-inherit", t("settings.hud.mode.inherit_global"))
        });
        Some(
            v_flex()
                .debug_selector(|| "hud-dxvk-fps".into())
                .gap_1()
                .child(SectionCard::new().row(row))
                .children(restore)
                .into_any_element(),
        )
    }
    pub(super) fn write_dxvk_counter(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        let store = &irori_ui::backend(cx).settings;
        match &self.scope {
            HudPanelScope::Global => {
                store.update_app(|s| s.game.show_fps = enabled.unwrap_or_default())
            }
            HudPanelScope::PerGame { id, .. } => {
                let default = store.app().game.show_fps;
                store.set_game_value(
                    id,
                    "showFps",
                    enabled
                        .filter(|v| *v != default)
                        .map(serde_json::Value::Bool),
                );
            }
        }
        cx.notify();
    }

    pub(super) fn render_opengl_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.show_opengl_compat()
            || !self.is_editing_profile()
            || self.game.mode == GameHudMode::Disabled
        {
            return None;
        }
        let p = self.active_mangohud();
        let wrapper_on = p.uses_opengl_wrapper();
        Some(
            SectionCard::new()
                .title(t("settings.hud.group.opengl"))
                .rows(vec![
                    metric_switch_row(
                        "hud-opengl-wrapper",
                        "hud-opengl-wrapper-help",
                        t("settings.hud.opengl_wrapper.label"),
                        t("settings.hud.opengl_wrapper.help"),
                        wrapper_on,
                        false,
                        cx.listener(|this, on: &bool, w, cx| {
                            this.edit_mangohud(w, cx, |p| p.disable_opengl_wrapper = !*on)
                        }),
                    ),
                    metric_switch_row(
                        "hud-mangohud-dlsym",
                        "hud-mangohud-dlsym-help",
                        t("settings.hud.mangohud_dlsym.label"),
                        t("settings.hud.mangohud_dlsym.help"),
                        p.mangohud_dlsym,
                        !wrapper_on,
                        cx.listener(|this, on: &bool, w, cx| {
                            this.edit_mangohud(w, cx, |p| p.mangohud_dlsym = *on)
                        }),
                    ),
                ])
                .into_any_element(),
        )
    }

    pub(super) fn render_metal_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let grid = render_metal_position_grid(
            self.active_metal().alignment,
            move |align, _, _, cx| {
                let _ = weak.update(cx, |this, cx| this.edit_metal(cx, |m| m.alignment = align));
            },
            cx,
        );
        SectionCard::new()
            .title(t("settings.hud.group.metal"))
            .opt_row(self.is_editing_profile().then(|| {
                SettingRow::new(t("settings.hud.metal.alignment.label"), grid)
                    .help(t("settings.hud.metal.alignment.help"))
                    .stacked(true)
                    .into_any_element()
            }))
            .row(
                div()
                    .px_4()
                    .py_3()
                    .child(muted(t("settings.hud.metal.note"), cx))
                    .into_any_element(),
            )
            .into_any_element()
    }
}
