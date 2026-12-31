//! Sample HUD over the scoped game artwork, with identical layout in the studio and drawer.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_settings_schema::{HudOrientation, HudPosition, MangoHudProfile, ThemeHudColors};
use irori_ui::i18n::t;

use super::choices::{hex_color, palette};
use crate::Colors;
use crate::row_helpers::bp_chip;
use irori_ui_dialogs::perf::PerfSnapshot;

/// Sample vertical offsets (top margin in px inside a 16px plot) matching
/// MangoHud's jagged green frametime waveform.
const FRAMETIME_WAVE_TOP_PX: [f32; 28] = [
    8.0, 8.0, 7.0, 9.0, 6.0, 9.0, 8.0, 7.0, 8.0, 8.0, 8.0, 7.0, 9.0, 7.0, 8.0, 8.0, 6.0, 9.0, 7.0,
    8.0, 8.0, 7.0, 8.0, 5.0, 10.0, 7.0, 8.0, 8.0,
];

// Intrinsic sample coordinates scale with the same rem as the surrounding controls.
fn unit(value: f32) -> gpui_kit::Rems {
    rems(value / 16.)
}

fn hud_line_row(
    horizontal: bool,
    k: &'static str,
    v: SharedString,
    col: gpui_kit::Hsla,
    text: gpui_kit::Hsla,
) -> gpui_kit::Div {
    h_flex()
        .when(horizontal, |d| d.gap(unit(3.0)))
        .when(!horizontal, |d| d.gap_2().justify_between())
        .when(!k.is_empty(), |d| {
            d.child(div().text_color(col).font_bold().child(k))
        })
        .child(div().text_color(text).child(v))
}

fn hud_vertical_graph(
    font_px: f32,
    col_fps: gpui_kit::Hsla,
    graph_color: gpui_kit::Hsla,
    minmax: SharedString,
) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .pt(unit(2.0))
        .gap(unit(1.5))
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .gap_1()
                .text_size(unit((font_px * 0.85).max(6.5)))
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
                .h(unit(11.0))
                .items_start()
                .bg(gpui_kit::white().opacity(0.08))
                .rounded(unit(2.0))
                .children(FRAMETIME_WAVE_TOP_PX.iter().take(20).map(|&top| {
                    div()
                        .flex_1()
                        .h_full()
                        .pt(unit((top * 0.65).clamp(1.0, 9.0)))
                        .child(div().w_full().h(unit(1.5)).bg(graph_color))
                })),
        )
}

fn sample_lines(
    p: &MangoHudProfile,
    colors: &ThemeHudColors,
    sim_fps: u32,
    sim_ms: f32,
) -> Vec<(&'static str, SharedString, gpui_kit::Hsla)> {
    let col_gpu = hex_color(&colors.gpu_color);
    let col_vram = hex_color(&colors.vram_color);
    let col_cpu = hex_color(&colors.cpu_color);
    let col_ram = hex_color(&colors.ram_color);
    let col_fps = hex_color(&colors.engine_color);
    let col_wine = hex_color(&colors.io_color);
    let col_bat = hex_color(&colors.battery_color);
    let col_neutral = hex_color(&colors.text_color);

    let mut lines: Vec<(&'static str, SharedString, gpui_kit::Hsla)> = Vec::new();
    let push_joined = |lines: &mut Vec<(&'static str, SharedString, gpui_kit::Hsla)>,
                       tag: &'static str,
                       col: gpui_kit::Hsla,
                       sep: &str,
                       parts: &[(bool, &'static str)]| {
        let active: Vec<&str> = parts.iter().filter(|p| p.0).map(|p| p.1).collect();
        if !active.is_empty() {
            lines.push((tag, SharedString::from(active.join(sep)), col));
        }
    };

    // Follow MangoHud's authentic top-to-bottom row order.
    push_joined(
        &mut lines,
        "GPU",
        col_gpu,
        " ",
        &[
            (p.gpu_stats, "74%"),
            (p.gpu_junction_temp, "72°C"),
            (!p.gpu_junction_temp && p.gpu_temp, "64°C"),
            (p.gpu_core_clock || p.gpu_mem_clock, "2450MHz"),
            (p.gpu_power, "185W"),
        ],
    );
    if p.vram {
        lines.push(("VRAM", SharedString::new_static("6.2GB"), col_vram));
    }
    push_joined(
        &mut lines,
        "CPU",
        col_cpu,
        " ",
        &[
            (p.cpu_stats, "38%"),
            (p.cpu_temp, "58°C"),
            (p.cpu_power, "62W"),
        ],
    );
    for (on, tag, val, col) in [
        (p.ram, "RAM", "11.4GB", col_ram),
        (p.resolution, "RES", "2560x1440", col_neutral),
    ] {
        if on {
            lines.push((tag, SharedString::new_static(val), col));
        }
    }
    push_joined(
        &mut lines,
        "WINE",
        col_wine,
        " · ",
        &[(p.wine, "Proton"), (p.winesync, "NTSYNC")],
    );
    push_joined(
        &mut lines,
        "SYS",
        col_neutral,
        " · ",
        &[
            (p.present_mode, "MAILBOX"),
            (p.fsr, "FSR"),
            (p.hdr, "HDR"),
            (p.gamemode, "GM"),
            (p.throttling_status, "THERM"),
        ],
    );
    if p.device_battery || p.gamepad_battery {
        lines.push(("BAT", SharedString::new_static("84%"), col_bat));
    }

    if p.fps || p.frametime {
        let fps_val: SharedString = match (p.fps, p.frametime || p.frame_timing) {
            (true, true) => format!("{sim_fps} FPS {sim_ms:.1}ms").into(),
            (false, true) => format!("{sim_ms:.1}ms").into(),
            _ => format!("{sim_fps} FPS").into(),
        };
        lines.push((
            if p.is_minimal_fps_frametime() {
                ""
            } else {
                "DXVK"
            },
            fps_val,
            col_fps,
        ));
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

    lines
}

pub fn render_hud_preview_stage(
    snap: &PerfSnapshot,
    c: Colors,
    id: Option<&irori_core::GameId>,
    height_rems: f32,
    cx: &mut App,
) -> AnyElement {
    let p = &snap.hud_profile;
    let sim_fps = p.fps_limit.filter(|&v| v > 0).unwrap_or(120);
    let sim_ms = 1000.0_f32 / (sim_fps as f32);

    let colors = palette(p, cx);
    let lines = sample_lines(p, &colors, sim_fps, sim_ms);
    let col_fps = hex_color(&colors.engine_color);
    let col_neutral = hex_color(&colors.text_color);
    let minimal_fps_frametime = p.is_minimal_fps_frametime();

    // Keep the simulated overlay compact inside the 16:9 mini-screen so corner
    // placement (`Position`) and `Font size` scaling remain immediately clear.
    let line_count = lines.len().max(1) as f32;
    let available = (height_rems - 2.0 - if p.frame_timing { 1.7 } else { 0.0 }).max(2.0);
    let font_px = (if line_count <= 3. { 14.0 } else { 11.5 } * p.font_scale.clamp(0.75, 1.50))
        .min((available * 13.0 / line_count - 1.0).max(6.0));
    let alpha = p.background_alpha.clamp(0.0, 1.0);
    let corner_px = f32::from(p.round_corners.min(10));
    let horizontal = p.orientation == HudOrientation::Horizontal;
    let compact = p.hud_compact;
    let show_graph = p.frame_timing;
    let graph_color = hex_color(&colors.frametime_color);
    let minmax: SharedString =
        format!("{:.1}-{:.1}ms", (sim_ms * 0.72).max(0.1), sim_ms * 1.38).into();

    let wave_bars = |count: usize, map_top: fn(f32) -> f32| {
        FRAMETIME_WAVE_TOP_PX.iter().take(count).map(move |&top| {
            div()
                .flex_1()
                .h_full()
                .pt(unit(map_top(top)))
                .child(div().w_full().h(unit(1.5)).bg(graph_color))
        })
    };

    let base_hud = if horizontal {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap(unit(if compact { 4.0 } else { 6.0 }))
            .py(unit(if compact { 2.0 } else { 3.5 }))
            .line_height(unit(font_px * 1.18))
    } else {
        v_flex()
            .when(!minimal_fps_frametime, |d| {
                d.min_w(rems(if compact { 6.6 } else { 7.8 }))
            })
            .gap(unit(if compact { 0.5 } else { 1.5 }))
            .py(unit(if compact { 3.0 } else { 5.0 }))
            .line_height(unit(font_px * 1.16))
    };

    let hud_box = base_hud
        .px(unit(if compact { 5.0 } else { 7.0 }))
        .rounded(unit(corner_px))
        .max_w_full()
        .max_h_full()
        .overflow_hidden()
        .bg(hex_color(&colors.background_color).opacity(alpha))
        .border_1()
        .border_color(gpui_kit::white().opacity(if alpha > 0.08 { 0.18 } else { 0.0 }))
        .text_size(unit(font_px))
        .when(minimal_fps_frametime, |d| {
            d.child(
                h_flex()
                    .items_baseline()
                    .gap_1()
                    .text_color(col_neutral)
                    .child(
                        div()
                            .text_size(unit(font_px * 1.75))
                            .line_height(unit(font_px * 2.))
                            .font_bold()
                            .child(sim_fps.to_string()),
                    )
                    .child(div().font_semibold().child("FPS"))
                    .child(
                        div()
                            .text_size(unit(font_px * 0.85))
                            .child(format!("{sim_ms:.1} ms")),
                    ),
            )
        })
        .when(!minimal_fps_frametime, |d| {
            d.children(
                lines
                    .into_iter()
                    .map(|(k, v, col)| hud_line_row(horizontal, k, v, col, col_neutral)),
            )
        })
        .when(show_graph && horizontal, |d| {
            d.child(
                h_flex()
                    .w(unit(34.0))
                    .h(unit(10.0))
                    .items_start()
                    .children(wave_bars(12, |top| (top - 3.0).max(1.0))),
            )
        })
        .when(show_graph && !horizontal, |d| {
            d.child(hud_vertical_graph(font_px, col_fps, graph_color, minmax))
        })
        .into_any_element();

    div()
        .debug_selector(|| "bp-hud-sample".into())
        .relative()
        .w_full()
        .h(rems(height_rems))
        .rounded(rems(0.8))
        .border_2()
        .border_color(c.foreground.opacity(0.16))
        .overflow_hidden()
        .flex_shrink_0()
        .child(super::scene(id, c, 0.9, cx))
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
                        bp_chip(
                            t("bigpicture.perf.hud_off_preview"),
                            gpui_kit::black().opacity(0.55),
                            gpui_kit::white().opacity(0.85),
                        )
                        .px_3()
                        .py_1()
                        .text_sm(),
                    )
                }),
        )
        .into_any_element()
}
