//! Framed 16:9 MangoHud live preview stage shared by Perf Studio and HUD Customizer.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_core::{HudOrientation, HudPosition};
use irori_ui::i18n::t;

use super::super::actions::PerfSnapshot;
use crate::view::Colors;

/// Sample vertical offsets (top margin in px inside a 16px plot) matching
/// MangoHud's jagged green frametime waveform.
const FRAMETIME_WAVE_TOP_PX: [f32; 28] = [
    8.0, 8.0, 7.0, 9.0, 6.0, 9.0, 8.0, 7.0, 8.0, 8.0, 8.0, 7.0, 9.0, 7.0, 8.0, 8.0, 6.0, 9.0, 7.0,
    8.0, 8.0, 7.0, 8.0, 5.0, 10.0, 7.0, 8.0, 8.0,
];

/// Reusable simulated 16:9 MangoHud viewport stage used by both `Overlay::PerfStudio`
/// and the 2-column `Overlay::HudCustomizer` modal.
pub(crate) fn render_hud_preview_stage(
    snap: &PerfSnapshot,
    c: Colors,
    is_dark: bool,
    height_rems: f32,
) -> AnyElement {
    let p = &snap.hud_profile;
    let sim_fps = p.fps_limit.filter(|&v| v > 0).unwrap_or(120);
    let sim_ms = 1000.0_f32 / (sim_fps as f32);

    // Authentic MangoHud per-group colors.
    let col_gpu = gpui_kit::hsla(142.0 / 360.0, 0.58, 0.50, 1.0);
    let col_vram = gpui_kit::hsla(286.0 / 360.0, 0.48, 0.62, 1.0);
    let col_cpu = gpui_kit::hsla(202.0 / 360.0, 0.66, 0.56, 1.0);
    let col_ram = gpui_kit::hsla(332.0 / 360.0, 0.52, 0.62, 1.0);
    let col_fps = gpui_kit::hsla(42.0 / 360.0, 0.85, 0.64, 1.0);
    let col_wine = gpui_kit::hsla(8.0 / 360.0, 0.72, 0.64, 1.0);
    let col_bat = gpui_kit::hsla(28.0 / 360.0, 0.84, 0.66, 1.0);
    let col_neutral = gpui_kit::hsla(214.0 / 360.0, 0.20, 0.76, 1.0);

    let mut lines: Vec<(&'static str, SharedString, gpui_kit::Hsla)> = Vec::new();

    // Follow MangoHud's authentic top-to-bottom row order.
    let mut gpu_parts: Vec<&'static str> = Vec::new();
    if p.gpu_stats {
        gpu_parts.push("74%");
    }
    if p.gpu_junction_temp {
        gpu_parts.push("72°C");
    } else if p.gpu_temp {
        gpu_parts.push("64°C");
    }
    if p.gpu_core_clock || p.gpu_mem_clock {
        gpu_parts.push("2450MHz");
    }
    if p.gpu_power {
        gpu_parts.push("185W");
    }
    if !gpu_parts.is_empty() {
        lines.push(("GPU", SharedString::from(gpu_parts.join(" ")), col_gpu));
    }
    if p.vram {
        lines.push(("VRAM", SharedString::new_static("6.2GB"), col_vram));
    }

    let mut cpu_parts: Vec<&'static str> = Vec::new();
    if p.cpu_stats {
        cpu_parts.push("38%");
    }
    if p.cpu_temp {
        cpu_parts.push("58°C");
    }
    if p.cpu_power {
        cpu_parts.push("62W");
    }
    if !cpu_parts.is_empty() {
        lines.push(("CPU", SharedString::from(cpu_parts.join(" ")), col_cpu));
    }
    if p.ram {
        lines.push(("RAM", SharedString::new_static("11.4GB"), col_ram));
    }
    if p.resolution {
        lines.push(("RES", SharedString::new_static("2560x1440"), col_neutral));
    }
    if p.wine || p.winesync {
        let mut w = Vec::new();
        if p.wine {
            w.push("Proton");
        }
        if p.winesync {
            w.push("NTSYNC");
        }
        lines.push(("WINE", SharedString::from(w.join(" · ")), col_wine));
    }
    if p.present_mode || p.fsr || p.hdr || p.gamemode || p.throttling_status {
        let mut tags = Vec::new();
        if p.present_mode {
            tags.push("MAILBOX");
        }
        if p.fsr {
            tags.push("FSR");
        }
        if p.hdr {
            tags.push("HDR");
        }
        if p.gamemode {
            tags.push("GM");
        }
        if p.throttling_status {
            tags.push("THERM");
        }
        lines.push(("SYS", SharedString::from(tags.join(" · ")), col_neutral));
    }
    if p.device_battery || p.gamepad_battery {
        lines.push(("BAT", SharedString::new_static("84%"), col_bat));
    }
    if p.fps || p.frametime {
        let fps_val: SharedString = match (p.fps, p.frametime || p.frame_timing) {
            (true, true) => format!("{sim_fps} FPS {sim_ms:.1}ms").into(),
            (true, false) => format!("{sim_fps} FPS").into(),
            (false, true) => format!("{sim_ms:.1}ms").into(),
            (false, false) => format!("{sim_fps} FPS").into(),
        };
        lines.push(("DXVK", fps_val, col_fps));
    }
    if p.fps_avg {
        let avg = ((sim_fps as f32) * 0.96).round() as u32;
        lines.push(("AVG", format!("{avg} FPS").into(), col_fps));
    }
    if p.fps_1_low {
        let low = ((sim_fps as f32) * 0.82).round() as u32;
        lines.push(("1% Low", format!("{low} FPS").into(), col_fps));
    }
    if lines.is_empty() && !p.frame_timing {
        lines.push(("FPS", format!("{sim_fps}").into(), col_fps));
    }

    // Keep the simulated overlay compact inside the 16:9 mini-screen so corner
    // placement (`Position`) and `Font size` scaling remain immediately clear.
    let font_px = (8.2 * p.font_scale.clamp(0.75, 1.50)).round().max(6.5);
    let alpha = p.background_alpha.clamp(0.0, 1.0);
    let corner_px = f32::from(p.round_corners.min(10));
    let horizontal = p.orientation == HudOrientation::Horizontal;
    let compact = p.hud_compact;
    let show_graph = p.frame_timing;
    let graph_color = gpui_kit::hsla(135.0 / 360.0, 0.78, 0.56, 1.0);
    let minmax: SharedString =
        format!("{:.1}-{:.1}ms", (sim_ms * 0.72).max(0.1), sim_ms * 1.38).into();

    let hud_box = if horizontal {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap(if compact { px(4.0) } else { px(6.0) })
            .px(if compact { px(5.0) } else { px(7.0) })
            .py(if compact { px(2.0) } else { px(3.5) })
            .rounded(px(corner_px))
            .bg(gpui_kit::black().opacity(alpha))
            .border_1()
            .border_color(gpui_kit::white().opacity(if alpha > 0.08 { 0.18 } else { 0.0 }))
            .text_size(px(font_px))
            .line_height(px(font_px * 1.18))
            .children(lines.into_iter().map(|(k, v, col)| {
                h_flex()
                    .gap(px(3.0))
                    .child(div().text_color(col).font_bold().child(k))
                    .child(div().text_color(gpui_kit::white()).child(v))
            }))
            .when(show_graph, |d| {
                d.child(h_flex().w(px(34.0)).h(px(10.0)).items_start().children(
                    FRAMETIME_WAVE_TOP_PX.iter().take(12).map(|&top| {
                        div()
                            .flex_1()
                            .h_full()
                            .pt(px((top - 3.0).max(1.0)))
                            .child(div().w_full().h(px(1.5)).bg(graph_color))
                    }),
                ))
            })
            .into_any_element()
    } else {
        v_flex()
            .min_w(rems(if compact { 6.6 } else { 7.8 }))
            .gap(if compact { px(0.5) } else { px(1.5) })
            .px(if compact { px(5.0) } else { px(7.0) })
            .py(if compact { px(3.0) } else { px(5.0) })
            .rounded(px(corner_px))
            .bg(gpui_kit::black().opacity(alpha))
            .border_1()
            .border_color(gpui_kit::white().opacity(if alpha > 0.08 { 0.18 } else { 0.0 }))
            .text_size(px(font_px))
            .line_height(px(font_px * 1.16))
            .children(lines.into_iter().map(|(k, v, col)| {
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(div().text_color(col).font_bold().child(k))
                    .child(div().text_color(gpui_kit::white()).child(v))
            }))
            .when(show_graph, |d| {
                d.child(
                    v_flex()
                        .w_full()
                        .pt(px(2.0))
                        .gap(px(1.5))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .gap_1()
                                .text_size(px((font_px * 0.85).max(6.5)))
                                .child(div().text_color(col_fps).font_semibold().child("FT"))
                                .child(
                                    div()
                                        .text_color(gpui_kit::white().opacity(0.85))
                                        .child(minmax),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .h(px(11.0))
                                .items_start()
                                .bg(gpui_kit::white().opacity(0.08))
                                .rounded(px(2.0))
                                .children(FRAMETIME_WAVE_TOP_PX.iter().take(20).map(|&top| {
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .pt(px((top * 0.65).clamp(1.0, 9.0)))
                                        .child(div().w_full().h(px(1.5)).bg(graph_color))
                                })),
                        ),
                )
            })
            .into_any_element()
    };

    // Contrasting simulated game-scene backdrop (bright sky-to-horizon bands)
    // so `Background opacity` (0%..100%) and corner `Position` are obvious.
    let scene_backdrop = v_flex()
        .absolute()
        .inset_0()
        .size_full()
        .child(div().flex_1().w_full().bg(gpui_kit::hsla(
            214.0 / 360.0,
            0.36,
            if is_dark { 0.24 } else { 0.34 },
            1.0,
        )))
        .child(
            div()
                .h(rems(height_rems * 0.24))
                .w_full()
                .bg(gpui_kit::hsla(
                    34.0 / 360.0,
                    0.42,
                    if is_dark { 0.28 } else { 0.38 },
                    1.0,
                )),
        )
        .child(
            div()
                .h(rems(height_rems * 0.32))
                .w_full()
                .bg(gpui_kit::hsla(
                    222.0 / 360.0,
                    0.26,
                    if is_dark { 0.16 } else { 0.24 },
                    1.0,
                )),
        );

    div()
        .relative()
        .w_full()
        .h(rems(height_rems))
        .rounded(rems(0.8))
        .border_2()
        .border_color(c.foreground.opacity(0.16))
        .overflow_hidden()
        .child(scene_backdrop)
        .child(
            div()
                .relative()
                .size_full()
                .p_2()
                .flex()
                .map(|d| match p.position {
                    HudPosition::TopLeft => d.items_start().justify_start(),
                    HudPosition::TopCenter => d.items_start().justify_center(),
                    HudPosition::TopRight => d.items_start().justify_end(),
                    HudPosition::BottomLeft => d.items_end().justify_start(),
                    HudPosition::BottomCenter => d.items_end().justify_center(),
                    HudPosition::BottomRight => d.items_end().justify_end(),
                    HudPosition::MiddleLeft => d.items_center().justify_start(),
                    HudPosition::MiddleRight => d.items_center().justify_end(),
                })
                .when(snap.hud_enabled, |d| d.child(hud_box))
                .when(!snap.hud_enabled, |d| {
                    d.items_center().justify_center().child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(gpui_kit::black().opacity(0.55))
                            .text_sm()
                            .text_color(gpui_kit::white().opacity(0.85))
                            .child(t("bigpicture.perf.hud_off_preview")),
                    )
                }),
        )
        .into_any_element()
}
