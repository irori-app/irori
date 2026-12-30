//! Framed 16:9 MangoHud live preview stage shared by Perf Studio and HUD Customizer.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_settings_schema::{HudOrientation, HudPosition};
use irori_ui::i18n::t;

use super::super::actions::PerfSnapshot;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::row_helpers::bp_chip;

/// Sample vertical offsets (top margin in px inside a 16px plot) matching
/// MangoHud's jagged green frametime waveform.
const FRAMETIME_WAVE_TOP_PX: [f32; 28] = [
    8.0, 8.0, 7.0, 9.0, 6.0, 9.0, 8.0, 7.0, 8.0, 8.0, 8.0, 7.0, 9.0, 7.0, 8.0, 8.0, 6.0, 9.0, 7.0,
    8.0, 8.0, 7.0, 8.0, 5.0, 10.0, 7.0, 8.0, 8.0,
];

fn hud_line_row(
    horizontal: bool,
    k: &'static str,
    v: SharedString,
    col: gpui_kit::Hsla,
) -> gpui_kit::Div {
    h_flex()
        .when(horizontal, |d| d.gap(px(3.0)))
        .when(!horizontal, |d| d.gap_2().justify_between())
        .when(!k.is_empty(), |d| {
            d.child(div().text_color(col).font_bold().child(k))
        })
        .child(div().text_color(gpui_kit::white()).child(v))
}

fn hud_vertical_graph(
    font_px: f32,
    col_fps: gpui_kit::Hsla,
    graph_color: gpui_kit::Hsla,
    minmax: SharedString,
) -> gpui_kit::Div {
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
        )
}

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

    let hsl = |h: f32, s, l| gpui_kit::hsla(h / 360.0, s, l, 1.0);
    let col_gpu = hsl(142.0, 0.58, 0.50);
    let col_vram = hsl(286.0, 0.48, 0.62);
    let col_cpu = hsl(202.0, 0.66, 0.56);
    let col_ram = hsl(332.0, 0.52, 0.62);
    let col_fps = hsl(42.0, 0.85, 0.64);
    let col_wine = hsl(8.0, 0.72, 0.64);
    let col_bat = hsl(28.0, 0.84, 0.66);
    let col_neutral = hsl(214.0, 0.20, 0.76);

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
    let minimal_fps_frametime = p.is_minimal_fps_frametime();
    if p.fps || p.frametime {
        let fps_val: SharedString = match (p.fps, p.frametime || p.frame_timing) {
            (true, true) => format!("{sim_fps} FPS {sim_ms:.1}ms").into(),
            (false, true) => format!("{sim_ms:.1}ms").into(),
            _ => format!("{sim_fps} FPS").into(),
        };
        lines.push((
            if minimal_fps_frametime { "" } else { "DXVK" },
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

    // Keep the simulated overlay compact inside the 16:9 mini-screen so corner
    // placement (`Position`) and `Font size` scaling remain immediately clear.
    let font_px = (8.2 * p.font_scale.clamp(0.75, 1.50)).round().max(6.5);
    let alpha = p.background_alpha.clamp(0.0, 1.0);
    let corner_px = f32::from(p.round_corners.min(10));
    let horizontal = p.orientation == HudOrientation::Horizontal;
    let compact = p.hud_compact;
    let show_graph = p.frame_timing;
    let graph_color = hsl(135.0, 0.78, 0.56);
    let minmax: SharedString =
        format!("{:.1}-{:.1}ms", (sim_ms * 0.72).max(0.1), sim_ms * 1.38).into();

    let wave_bars = |count: usize, map_top: fn(f32) -> f32| {
        FRAMETIME_WAVE_TOP_PX.iter().take(count).map(move |&top| {
            div()
                .flex_1()
                .h_full()
                .pt(px(map_top(top)))
                .child(div().w_full().h(px(1.5)).bg(graph_color))
        })
    };

    let base_hud = if horizontal {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(if compact { 4.0 } else { 6.0 }))
            .py(px(if compact { 2.0 } else { 3.5 }))
            .line_height(px(font_px * 1.18))
    } else {
        v_flex()
            .when(!minimal_fps_frametime, |d| {
                d.min_w(rems(if compact { 6.6 } else { 7.8 }))
            })
            .gap(px(if compact { 0.5 } else { 1.5 }))
            .py(px(if compact { 3.0 } else { 5.0 }))
            .line_height(px(font_px * 1.16))
    };

    let hud_box = base_hud
        .px(px(if compact { 5.0 } else { 7.0 }))
        .rounded(px(corner_px))
        .bg(gpui_kit::black().opacity(alpha))
        .border_1()
        .border_color(gpui_kit::white().opacity(if alpha > 0.08 { 0.18 } else { 0.0 }))
        .text_size(px(font_px))
        .children(
            lines
                .into_iter()
                .map(|(k, v, col)| hud_line_row(horizontal, k, v, col)),
        )
        .when(show_graph && horizontal, |d| {
            d.child(
                h_flex()
                    .w(px(34.0))
                    .h(px(10.0))
                    .items_start()
                    .children(wave_bars(12, |top| (top - 3.0).max(1.0))),
            )
        })
        .when(show_graph && !horizontal, |d| {
            d.child(hud_vertical_graph(font_px, col_fps, graph_color, minmax))
        })
        .into_any_element();

    // Contrasting simulated game-scene backdrop (bright sky-to-horizon bands)
    // so `Background opacity` (0%..100%) and corner `Position` are obvious.
    let bands = [
        (214.0, 0.36, if is_dark { 0.24 } else { 0.34 }, None),
        (34.0, 0.42, if is_dark { 0.28 } else { 0.38 }, Some(0.24)),
        (222.0, 0.26, if is_dark { 0.16 } else { 0.24 }, Some(0.32)),
    ];
    let scene_backdrop = v_flex()
        .absolute()
        .inset_0()
        .size_full()
        .children(bands.into_iter().map(|(hue, sat, lum, frac)| {
            div()
                .w_full()
                .when_some(frac, |d, f| d.h(rems(height_rems * f)))
                .when(frac.is_none(), |d| d.flex_1())
                .bg(hsl(hue, sat, lum))
        }));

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
