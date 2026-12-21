//! Overlay card and frametime graph rendering for [`HudPreview`].

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_core::{HudPosition, MetalHudAlignment};

use super::HudPreview;
use super::cache::PreviewCell;

const METAL_BARS_PX: [f32; 16] = [
    5.0, 5.5, 5.0, 6.0, 5.5, 5.0, 7.0, 5.5, 5.0, 5.5, 6.5, 5.0, 5.5, 5.0, 5.5, 5.0,
];

/// Deterministic vertical offsets (top margin in px inside a 16px plot) for the
/// MangoHud-style jagged green frametime waveform.
const FRAMETIME_WAVE_TOP_PX: [f32; 38] = [
    8.0, 8.0, 7.0, 9.0, 6.0, 9.0, 8.0, 7.0, 8.0, 8.0, 8.0, 7.0, 9.0, 7.0, 8.0, 8.0, 6.0, 9.0, 7.0,
    8.0, 8.0, 8.0, 7.0, 8.0, 9.0, 7.0, 8.0, 8.0, 7.0, 8.0, 5.0, 10.0, 7.0, 8.0, 8.0, 7.0, 8.0, 8.0,
];

fn render_extra_chips(extras: &[PreviewCell], scale: f32) -> impl Iterator<Item = Div> + '_ {
    let size = px((11.5 * scale).max(9.));
    extras.iter().map(move |chip| {
        div()
            .text_size(size)
            .font_semibold()
            .text_color(chip.color)
            .child(chip.value.clone())
    })
}

fn render_grid_col(cell: Option<&PreviewCell>, scale: f32) -> Div {
    h_flex()
        .w(rems(5.6 * scale))
        .justify_end()
        .when_some(cell, |el, c| el.child(render_metric_cell(c, false, scale)))
}

fn render_frametime_plot(
    color: Hsla,
    histogram: bool,
    count: usize,
    width: Option<f32>,
    height: f32,
    top_shift: f32,
) -> Div {
    let base = match width {
        Some(w) => h_flex().w(px(w)).h(px(height)),
        None => h_flex().w_full().h(px(height)),
    };
    let tops = FRAMETIME_WAVE_TOP_PX.iter().take(count).map(|&t| {
        if top_shift > 0.0 {
            (t - top_shift).max(1.0)
        } else {
            t
        }
    });
    if histogram {
        base.items_end().gap(px(1.)).children(tops.map(|top| {
            let h = (height - top).clamp(3.0, height - 2.0);
            div().flex_1().h(px(h)).rounded_t(px(1.)).bg(color)
        }))
    } else {
        base.items_start().children(tops.map(|top| {
            div()
                .flex_1()
                .h_full()
                .pt(px(top))
                .child(div().w_full().h(px(1.5)).bg(color))
        }))
    }
}

fn bold_line(size_px: f32, color: Hsla, text: SharedString) -> Div {
    div()
        .text_size(px(size_px))
        .font_bold()
        .line_height(gpui_kit::relative(1.05))
        .text_color(color)
        .child(text)
}

impl HudPreview {
    pub(super) fn render_mangohud_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let c = &self.cache;
        let scale = c.font_scale;
        let inner = if c.minimal_fps_only {
            render_metric_cell(
                &PreviewCell::with_unit(c.fps_only_value.clone(), "FPS", c.fps_only_color),
                true,
                scale,
            )
        } else if c.minimal_fps_frametime {
            h_flex()
                .items_center()
                .gap_2()
                .child(render_metric_cell(
                    &PreviewCell::with_unit(
                        c.fps_only_value.clone(),
                        SharedString::new_static("FPS"),
                        c.fps_only_color,
                    ),
                    false,
                    scale,
                ))
                .child(render_metric_cell(
                    &PreviewCell::with_unit(
                        c.frametime_value.clone(),
                        SharedString::new_static("ms"),
                        c.text_color,
                    ),
                    false,
                    scale,
                ))
        } else if c.horizontal {
            let segs = c.horizontal_segments.iter().map(|seg| {
                let lbl = (!seg.label.is_empty()).then(|| {
                    bold_line(13. * scale, seg.label_color, seg.label.clone())
                        .max_w(rems(11. * scale))
                        .truncate()
                });
                h_flex().items_center().gap_1p5().children(lbl).children(
                    seg.cells
                        .iter()
                        .map(|cell| render_metric_cell(cell, false, scale)),
                )
            });
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .children(segs)
                .when(!c.extras.is_empty(), |bar| {
                    bar.child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .children(render_extra_chips(&c.extras, scale)),
                    )
                })
                .when(c.show_frametime_graph, |bar| {
                    bar.child(render_frametime_plot(
                        c.frametime_color,
                        c.show_histogram,
                        16,
                        Some(48.0),
                        14.0,
                        2.0,
                    ))
                })
        } else {
            let rows = c.grid_rows.iter().map(|row| {
                let lbl = bold_line(14. * scale, row.label_color, row.label.clone())
                    .w(rems(7.2 * scale))
                    .max_w(rems(11. * scale))
                    .truncate();
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .child(lbl)
                    .child(render_grid_col(row.col2.as_ref(), scale))
                    .child(render_grid_col(row.col3.as_ref(), scale))
            });
            let graph = c.show_frametime_graph.then(|| {
                let cap_px = (10.0 * scale).max(8.5);
                let minmax = div()
                    .text_size(px(cap_px))
                    .font_semibold()
                    .line_height(gpui_kit::relative(1.05))
                    .text_color(c.text_color)
                    .child(c.frametime_minmax.clone());
                let hdr = h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(bold_line(
                        cap_px,
                        c.engine_color,
                        SharedString::new_static("Frametime"),
                    ))
                    .child(minmax);
                v_flex()
                    .w_full()
                    .pt_1()
                    .gap_1()
                    .child(hdr)
                    .child(render_frametime_plot(
                        c.frametime_color,
                        c.show_histogram,
                        38,
                        None,
                        18.0,
                        0.0,
                    ))
            });
            v_flex()
                .min_w(rems(19. * scale))
                .gap(if c.hud_compact { px(1.) } else { px(2.) })
                .children(rows)
                .when(!c.extras.is_empty(), |stack| {
                    stack.child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .pt_1()
                            .children(render_extra_chips(&c.extras, scale)),
                    )
                })
                .children(graph)
        };

        div()
            .bg(c.bg_color)
            .rounded(px(f32::from(c.round_corners)))
            .px(if c.hud_compact { px(6.) } else { px(10.) })
            .py(if c.hud_compact { px(5.) } else { px(8.) })
            .font_family(cx.theme().mono_font_family.clone())
            .when(c.round_corners > 0, |d| {
                d.border_1().border_color(gpui_kit::hsla(0., 0., 1., 0.06))
            })
            .child(inner.opacity(c.alpha))
    }

    pub(super) fn render_metal_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let text = gpui_kit::hsla(0., 0., 0.96, 1.0);
        let dim = gpui_kit::hsla(0., 0., 0.72, 1.0);
        let accent = gpui_kit::hsla(0.38, 0.72, 0.56, 1.0);
        v_flex()
            .bg(gpui_kit::hsla(0., 0., 0.06, 0.84))
            .rounded(px(8.))
            .px_3()
            .py_2()
            .gap_1()
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .border_1()
            .border_color(gpui_kit::hsla(0., 0., 1., 0.14))
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(div().font_semibold().text_color(text).child("Metal"))
                    .child(div().text_color(dim).child("2560x1440")),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(div().font_bold().text_color(accent).child("120.0 FPS"))
                    .child(div().text_color(text).child("8.3 ms")),
            )
            .child(
                h_flex()
                    .gap_3()
                    .text_color(dim)
                    .child("GPU 6.1 ms")
                    .child("MEM 4.2 GB"),
            )
            .child(h_flex().items_end().gap(px(2.)).h(px(10.)).children(
                METAL_BARS_PX.map(|h| div().w(px(3.)).h(px(h)).rounded(px(1.)).bg(accent)),
            ))
    }
}

pub(super) fn render_metric_cell(cell: &PreviewCell, large: bool, scale: f32) -> Div {
    let val_px = (if large { 18.0 } else { 14.0 }) * scale;
    let unit_px = ((if large { 10.0 } else { 8.5 }) * scale).max(7.5);
    h_flex()
        .items_start()
        .gap(px(1.))
        .text_color(cell.color)
        .child(
            div()
                .text_size(px(val_px))
                .font_bold()
                .line_height(gpui_kit::relative(1.05))
                .child(cell.value.clone()),
        )
        .when_some(cell.unit.as_ref(), |row, unit| {
            row.child(
                div()
                    .text_size(px(unit_px))
                    .font_bold()
                    .line_height(gpui_kit::relative(1.05))
                    .pt(px(0.5))
                    .child(unit.clone()),
            )
        })
}

pub(super) fn align_mangohud(stage: Div, pos: HudPosition) -> Div {
    match pos {
        HudPosition::TopLeft => stage.justify_start().items_start(),
        HudPosition::TopCenter => stage.justify_start().items_center(),
        HudPosition::TopRight => stage.justify_start().items_end(),
        HudPosition::MiddleLeft => stage.justify_center().items_start(),
        HudPosition::MiddleRight => stage.justify_center().items_end(),
        HudPosition::BottomLeft => stage.justify_end().items_start(),
        HudPosition::BottomCenter => stage.justify_end().items_center(),
        HudPosition::BottomRight => stage.justify_end().items_end(),
    }
}

pub(super) fn align_metal(stage: Div, align: MetalHudAlignment) -> Div {
    match align {
        MetalHudAlignment::TopLeft => stage.justify_start().items_start(),
        MetalHudAlignment::TopRight => stage.justify_start().items_end(),
        MetalHudAlignment::BottomLeft => stage.justify_end().items_start(),
        MetalHudAlignment::BottomRight => stage.justify_end().items_end(),
    }
}
