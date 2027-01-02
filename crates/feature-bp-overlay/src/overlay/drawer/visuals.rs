//! Fixed-height artwork, layout thumbnails and a simulated frame sequence for Quick Access.
use super::perf_quick::QuickSetting as Quick;
use super::studio::{Control, Engine, Page, grades, quality};
use super::{DrawerPane, DrawerRow, DrawerTab, OverlayDrawerView};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div, linear_color_stop,
    linear_gradient, rems,
};
use irori_settings_schema::{HudPreset, LsfgSettings};
use irori_ui::i18n::t;
use irori_ui_bigpicture::{
    Colors,
    performance::{self, scene},
    row_helpers::{bp_chip, bp_selectable_style},
    types::{hud_position_label, hud_preset_desc, hud_preset_label},
};
use irori_ui_dialogs::perf::{
    frame_preview::{FramePreview, rendered_frame},
    perf_domain::HUD_PRESETS_ALL,
};

fn diagram(preset: HudPreset, ink: Hsla, c: Colors) -> Div {
    let bar = |w, col| div().h(rems(0.19)).w(rems(w)).rounded_full().bg(col);
    let muted = ink.opacity(0.55);
    let layout = match preset {
        HudPreset::MinimalFps => h_flex()
            .gap_0p5()
            .child(bar(0.65, ink))
            .child(bar(0.25, muted)),
        HudPreset::HorizontalCompact => {
            h_flex()
                .gap_0p5()
                .children([bar(0.55, ink), bar(0.55, muted), bar(0.55, ink)])
        }
        HudPreset::CustomHorizontal => h_flex()
            .gap_1()
            .child(Icon::new(IconName::SlidersHorizontal).size(rems(0.9)))
            .child(bar(0.8, ink)),
        HudPreset::Custom => v_flex()
            .gap_1()
            .child(Icon::new(IconName::SlidersHorizontal).size(rems(0.9)))
            .child(bar(0.8, ink)),
        HudPreset::BalancedGaming | HudPreset::FullDiagnostics => {
            let full = preset == HudPreset::FullDiagnostics;
            v_flex()
                .gap(rems(0.17))
                .children((0..if full { 5 } else { 3 }).map(|i| {
                    h_flex()
                        .gap_1()
                        .child(bar(
                            if full { 1.0 } else { 0.75 },
                            if i % 2 == 0 { ink } else { muted },
                        ))
                        .child(bar(0.38, muted))
                }))
        }
    };
    h_flex()
        .justify_center()
        .items_center()
        .h(rems(2.3))
        .w_full()
        .rounded(rems(0.35))
        .border_1()
        .border_color(ink.opacity(0.28))
        .bg(c.background.opacity(0.06))
        .child(layout)
}

impl OverlayDrawerView {
    pub(super) fn visual_row(
        &self,
        row_ix: usize,
        row: &DrawerRow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layouts = *row == DrawerRow::PerfHudPreset;
        let (label, selected, values) = if layouts {
            let p = self.perf_snapshot(cx).hud_profile.preset;
            (
                t("bigpicture.perf.preset"),
                HUD_PRESETS_ALL.iter().position(|x| *x == p),
                HUD_PRESETS_ALL
                    .into_iter()
                    .map(hud_preset_label)
                    .collect::<Vec<_>>(),
            )
        } else if *row == DrawerRow::Studio(Control::Generation(Engine::Quality)) {
            (
                t("settings.framegen.mako.quality_mode"),
                quality(self),
                grades().to_vec(),
            )
        } else {
            return None;
        };
        let value = selected
            .and_then(|i| values.get(i).cloned())
            .unwrap_or_else(|| t("settings.hud.preset.custom"));
        let buttons = values.into_iter().enumerate().map(|(i, name)| {
            let target = row.clone();
            let active = Some(i) == selected;
            let ink = if active {
                c.primary_foreground
            } else {
                c.foreground.opacity(0.86)
            };
            let body = if layouts && let Some(p) = HUD_PRESETS_ALL.get(i) {
                diagram(*p, ink, c)
            } else {
                div()
                    .truncate()
                    .font_semibold()
                    .text_size(rems(0.86))
                    .child(name.clone())
            };
            h_flex()
                .id(("ov-pick", i))
                .role(Role::Button)
                .aria_label(name)
                .aria_selected(active)
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .justify_center()
                .h(rems(if layouts { 2.95 } else { 2.45 }))
                .p_1()
                .rounded(rems(0.6))
                .bg(if active {
                    c.primary
                } else {
                    c.background.opacity(0.68)
                })
                .text_color(ink)
                .when(!active, |d| {
                    d.hover(move |s| s.bg(c.foreground.opacity(0.14)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.stack.set_focused_row(row_ix);
                    if !active {
                        this.step_perf_row(
                            &target,
                            i as isize - selected.unwrap_or(0) as isize,
                            cx,
                        );
                    }
                    cx.notify();
                }))
                .child(body)
        });
        let base = v_flex()
            .id(("ov-visual", row_ix))
            .role(Role::MenuItem)
            .aria_selected(focused)
            .flex_shrink_0()
            .w_full()
            .gap_2()
            .rounded(rems(0.9))
            .border_2()
            .p_2p5()
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.stack.focused_row() != row_ix {
                    this.stack.set_focused_row(row_ix);
                    cx.notify();
                }
            }));
        Some(
            bp_selectable_style(base, focused, false, c)
                .child(
                    h_flex()
                        .gap_2()
                        .px_1()
                        .child(
                            Icon::new(if layouts {
                                IconName::LayoutGrid
                            } else {
                                IconName::Gauge
                            })
                            .size(rems(1.15)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_semibold()
                                .child(label),
                        )
                        .when(layouts || selected.is_none(), |d| {
                            d.child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .text_color(c.primary)
                                    .max_w(rems(15.))
                                    .truncate()
                                    .child(value),
                            )
                        }),
                )
                .child(h_flex().w_full().gap_1().children(buttons))
                .into_any_element(),
        )
    }

    pub(super) fn hero(
        &self,
        pane: DrawerPane,
        compact: bool,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match pane {
            DrawerPane::NativePanel => Some(self.panel_preview(c, cx)),
            DrawerPane::Root(DrawerTab::Performance) => {
                self.instrument_strip(compact, c, window, cx)
            }
            DrawerPane::HudFps if self.show_hud_preview() => {
                self.quick_preview(pane, compact, c, window, cx)
            }
            DrawerPane::HudFps if !compact => {
                let snap = self.perf_snapshot(cx);
                let live = self.live.hud.is_some_and(|s| s.visible);
                let state = if live {
                    t("bigpicture.perf.active_now")
                } else if snap.hud_enabled {
                    t("bigpicture.quick.profile")
                } else {
                    t("bigpicture.perf.inactive")
                };
                let color = if live { c.green } else { c.foreground };
                let summary = format!(
                    "{}  ·  {} {}",
                    hud_preset_label(snap.hud_profile.preset),
                    self.metric_count(None, &snap, cx),
                    t("settings.hud.color.group_metrics").to_lowercase()
                );
                Some(
                    v_flex()
                        .relative()
                        .w_full()
                        .flex_shrink_0()
                        .h(rems(8.35))
                        .rounded(rems(1.05))
                        .overflow_hidden()
                        .child(scene(Some(&self.game_id), c, 1.05, cx))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(rems(1.05))
                                .bg(linear_gradient(
                                    90.,
                                    linear_color_stop(c.background.opacity(0.97), 0.),
                                    linear_color_stop(c.background.opacity(0.12), 1.),
                                )),
                        )
                        .child(
                            v_flex()
                                .relative()
                                .size_full()
                                .justify_center()
                                .items_start()
                                .gap_1()
                                .px_4()
                                .child(
                                    h_flex()
                                        .rounded_full()
                                        .px_2()
                                        .py_1()
                                        .gap_1p5()
                                        .bg(c.background.opacity(0.92))
                                        .child(div().size(rems(0.48)).rounded_full().bg(color))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_bold()
                                                .text_color(color)
                                                .child(state),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_size(rems(1.58))
                                        .font_bold()
                                        .child(self.game_title.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_sm()
                                        .font_semibold()
                                        .child(summary),
                                ),
                        )
                        .into_any_element(),
                )
            }
            DrawerPane::FrameGen if self.simulate_off || self.engine_name().is_some() => {
                if compact {
                    self.quick_preview(pane, compact, c, window, cx)
                } else {
                    Some(self.frame_card(performance::display_hz(window, cx), c, cx))
                }
            }
            DrawerPane::FrameGen if !compact => Some(
                v_flex()
                    .relative()
                    .flex_shrink_0()
                    .w_full()
                    .h(rems(7.))
                    .rounded(rems(0.9))
                    .overflow_hidden()
                    .child(scene(Some(&self.game_id), c, 0.9, cx))
                    .child(
                        v_flex()
                            .relative()
                            .size_full()
                            .p_4()
                            .justify_end()
                            .rounded(rems(0.9))
                            .bg(c.background.opacity(0.65))
                            .child(
                                div()
                                    .font_bold()
                                    .text_xl()
                                    .truncate()
                                    .child(self.game_title.clone()),
                            )
                            .child(div().text_sm().child(t("bigpicture.perf.inactive"))),
                    )
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    fn frame_card(&self, hz: Option<u32>, c: Colors, cx: &mut App) -> AnyElement {
        let gs = &self.game_settings;
        let base = self.sample_fps;
        let example = LsfgSettings {
            enabled: true,
            multiplier: 4,
            ..Default::default()
        };
        let settings = if self.engine_name().is_none() {
            &example
        } else {
            &gs.lsfg
        };
        let FramePreview {
            output,
            adaptive,
            multiplier,
        } = FramePreview::new(settings, &gs.afmf, gs.smooth_motion, base, hz);
        let prefix = if adaptive { "≤" } else { "" };
        let total = if let Some(hz) = hz {
            format!("{prefix}{multiplier}×  ·  {hz} Hz")
        } else {
            format!("{prefix}{multiplier}×")
        };
        let rate = |n: String, ink| {
            h_flex()
                .gap_1()
                .items_center()
                .text_color(ink)
                .child(div().text_size(rems(2.05)).font_bold().child(n))
                .child(div().pt_2().font_bold().text_xs().child("FPS"))
        };
        let legend = |key, ink| {
            h_flex()
                .gap_1p5()
                .child(div().size(rems(0.5)).rounded_full().bg(ink))
                .child(div().text_sm().font_medium().child(t(key)))
        };
        let n = if output <= base {
            2
        } else {
            output.div_ceil(base).clamp(2, 5) + 1
        };
        let art = div()
            .relative()
            .w_full()
            .h(rems(6.9))
            .children((0..n).map(|i| {
                let native = i == 0 || i == n - 1;
                let level = i as f32 / (n - 1) as f32;
                let ink = if native { c.blue } else { c.primary };
                div()
                    .absolute()
                    .left(rems(0.2 + 15.1 * level))
                    .top(rems(0.75 - 0.6 * level))
                    .w(rems(8.65 + 1.35 * level))
                    .h(rems(5.0 + 1.15 * level))
                    .rounded(rems(0.65))
                    .overflow_hidden()
                    .shadow_md()
                    .border_1()
                    .border_color(ink)
                    .child(scene(Some(&self.game_id), c, 0.61, cx))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(rems(0.61))
                            .bg(ink.opacity(if native { 0.04 } else { 0.4 })),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_2()
                            .bottom_2()
                            .h(rems(0.21))
                            .w(rems(1.4))
                            .rounded_full()
                            .bg(ink),
                    )
            }));
        v_flex()
            .debug_selector(|| "bp-frame-sample".into())
            .flex_shrink_0()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(rems(1.1))
            .border_1()
            .border_color(c.foreground.opacity(0.13))
            .bg(linear_gradient(
                140.,
                linear_color_stop(c.background.blend(c.blue.opacity(0.13)), 0.),
                linear_color_stop(c.background.blend(c.foreground.opacity(0.04)), 1.),
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(self.game_title.clone()),
                    )
                    .child(bp_chip(
                        t("bigpicture.perf.preview"),
                        c.background.opacity(0.65),
                        c.foreground,
                    )),
            )
            .child(art)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(rate(base.to_string(), c.blue))
                    .child(div().text_xl().text_color(c.muted_foreground).child("→"))
                    .child(rate(
                        format!("{prefix}{output}"),
                        if output > base { c.primary } else { c.blue },
                    ))
                    .child(div().flex_1())
                    .child(bp_chip(total.into(), c.primary.opacity(0.14), c.primary)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .children((0..32).map(|i| {
                        let native = rendered_frame(i, base, output);
                        div()
                            .flex_1()
                            .h(rems(if native { 1.12 } else { 0.68 }))
                            .rounded(rems(0.16))
                            .bg(if native { c.blue } else { c.primary })
                    })),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(legend("bigpicture.perf.native_frames", c.blue))
                    .when(output > base, |d| {
                        d.child(legend("bigpicture.perf.generated_frames", c.primary))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn focused_tip(
        &self,
        row: Option<&DrawerRow>,
        c: Colors,
        cx: &App,
    ) -> Option<AnyElement> {
        let message = match row? {
            DrawerRow::PerfHudPreset => hud_preset_desc(self.perf_snapshot(cx).hud_profile.preset),
            DrawerRow::PerfHudPosition => {
                hud_position_label(self.perf_snapshot(cx).hud_profile.position)
            }
            DrawerRow::Quick(Quick::Sample | Quick::Simulate) | DrawerRow::FgLsfgMultiplier => {
                t("bigpicture.perf.sample_hint")
            }
            DrawerRow::Quick(Quick::Flow) => t("bigpicture.perf.flow_hint"),
            DrawerRow::Studio(Control::Sensor(m)) => self.sensor_tip(*m, cx),
            DrawerRow::Studio(Control::Open(Page::Advanced)) => {
                t("bigpicture.display.applies_next_session")
            }
            DrawerRow::Studio(Control::Generation(Engine::Quality)) => t(
                if self.engine_method() == irori_ui_dialogs::perf::perf_domain::FrameGenMethod::Mako
                {
                    "settings.framegen.mako.quality_mode_help"
                } else {
                    "bigpicture.perf.flow_hint"
                },
            ),
            DrawerRow::Studio(Control::Generation(Engine::Space)) => {
                t("settings.framegen.lsfg.color_space_help")
            }
            DrawerRow::Quick(Quick::Graph) => t("settings.hud.metric.frame_timing_help"),
            DrawerRow::Quick(Quick::Preview) => t("bigpicture.perf.preview"),
            _ => return None,
        };
        Some(
            h_flex()
                .flex_shrink_0()
                .px_2()
                .gap_2()
                .text_color(c.muted_foreground)
                .child(Icon::new(IconName::Info).size(rems(1.05)))
                .child(div().flex_1().min_w_0().text_sm().child(message))
                .into_any_element(),
        )
    }
}
