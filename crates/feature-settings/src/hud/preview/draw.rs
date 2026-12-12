//! Overlay card and frametime graph rendering for [`HudPreview`].

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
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

impl HudPreview {
    pub(super) fn render_mangohud_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let c = &self.cache;
        let mono = cx.theme().mono_font_family.clone();
        let card_pad_x = if c.hud_compact { px(6.) } else { px(10.) };
        let card_pad_y = if c.hud_compact { px(5.) } else { px(8.) };

        let mut card = div()
            .bg(c.palette.bg)
            .rounded(px(f32::from(c.round_corners)))
            .px(card_pad_x)
            .py(card_pad_y)
            .font_family(mono);

        if c.round_corners > 0 {
            card = card
                .border_1()
                .border_color(gpui_kit::hsla(0., 0., 1., 0.06));
        }

        let scale = c.font_scale;
        let inner = if c.minimal_fps_only {
            render_metric_cell(
                &PreviewCell::with_unit(
                    c.fps_only_value.clone(),
                    SharedString::new_static("FPS"),
                    c.fps_only_color,
                ),
                true,
                scale,
            )
        } else if c.horizontal {
            let mut bar = h_flex().flex_wrap().items_center().gap_3();
            for seg_data in &c.horizontal_segments {
                let mut seg = h_flex().items_center().gap_1p5();
                if !seg_data.label.is_empty() {
                    seg = seg.child(
                        div()
                            .max_w(rems(11. * scale))
                            .truncate()
                            .text_size(px(13. * scale))
                            .font_bold()
                            .line_height(gpui_kit::relative(1.05))
                            .text_color(seg_data.label_color)
                            .child(seg_data.label.clone()),
                    );
                }
                for cell in &seg_data.cells {
                    seg = seg.child(render_metric_cell(cell, false, scale));
                }
                bar = bar.child(seg);
            }
            if !c.extras.is_empty() {
                let mut extra_seg = h_flex().items_center().gap_2();
                for chip in &c.extras {
                    extra_seg = extra_seg.child(
                        div()
                            .text_size(px((11.5 * scale).max(9.)))
                            .font_semibold()
                            .text_color(chip.color)
                            .child(chip.value.clone()),
                    );
                }
                bar = bar.child(extra_seg);
            }
            if c.show_frametime_graph {
                bar = bar.child(render_frametime_wave_compact(
                    c.palette.frametime,
                    c.show_histogram,
                ));
            }
            bar
        } else {
            // MangoHud's `legacy_layout=false` 3-column table layout with bold
            // primary numbers and tiny superscript units (`FPS`, `ms`, `MHz`, `W`, `GiB`, `Jnc`).
            let mut stack =
                v_flex()
                    .min_w(rems(19. * scale))
                    .gap(if c.hud_compact { px(1.) } else { px(2.) });
            for row in &c.grid_rows {
                let col1 = div()
                    .w(rems(7.2 * scale))
                    .max_w(rems(11. * scale))
                    .truncate()
                    .text_size(px(14. * scale))
                    .font_bold()
                    .line_height(gpui_kit::relative(1.05))
                    .text_color(row.label_color)
                    .child(row.label.clone());

                let col2 = h_flex()
                    .w(rems(5.6 * scale))
                    .justify_end()
                    .when_some(row.col2.as_ref(), |el, cell| {
                        el.child(render_metric_cell(cell, false, scale))
                    });

                let col3 = h_flex()
                    .w(rems(5.6 * scale))
                    .justify_end()
                    .when_some(row.col3.as_ref(), |el, cell| {
                        el.child(render_metric_cell(cell, false, scale))
                    });

                stack = stack.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_1p5()
                        .child(col1)
                        .child(col2)
                        .child(col3),
                );
            }
            if !c.extras.is_empty() {
                let mut extra_row = h_flex().flex_wrap().gap_2().pt_1();
                for chip in &c.extras {
                    extra_row = extra_row.child(
                        div()
                            .text_size(px((11.5 * scale).max(9.)))
                            .font_semibold()
                            .text_color(chip.color)
                            .child(chip.value.clone()),
                    );
                }
                stack = stack.child(extra_row);
            }
            if c.show_frametime_graph {
                stack = stack.child(render_frametime_graph_block(
                    c.palette.engine,
                    c.palette.text,
                    c.palette.frametime,
                    c.frametime_minmax.clone(),
                    c.show_histogram,
                    scale,
                ));
            }
            stack
        };

        card = card.child(inner.opacity(c.alpha));
        card
    }

    pub(super) fn render_metal_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let bg = gpui_kit::hsla(0., 0., 0.06, 0.84);
        let text = gpui_kit::hsla(0., 0., 0.96, 1.0);
        let dim = gpui_kit::hsla(0., 0., 0.72, 1.0);
        let accent = gpui_kit::hsla(0.38, 0.72, 0.56, 1.0);
        v_flex()
            .bg(bg)
            .rounded(px(8.))
            .px_3()
            .py_2()
            .gap_1()
            .font_family(mono)
            .text_xs()
            .border_1()
            .border_color(gpui_kit::hsla(0., 0., 1., 0.14))
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .font_semibold()
                            .text_color(text)
                            .child(SharedString::new_static("Metal")),
                    )
                    .child(
                        div()
                            .text_color(dim)
                            .child(SharedString::new_static("2560x1440")),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .font_bold()
                            .text_color(accent)
                            .child(SharedString::new_static("120.0 FPS")),
                    )
                    .child(
                        div()
                            .text_color(text)
                            .child(SharedString::new_static("8.3 ms")),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .text_color(dim)
                    .child(SharedString::new_static("GPU 6.1 ms"))
                    .child(SharedString::new_static("MEM 4.2 GB")),
            )
            .child(render_metal_bars(accent))
    }
}

pub(super) fn render_metric_cell(cell: &PreviewCell, large: bool, scale: f32) -> gpui_kit::Div {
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

pub(super) fn align_mangohud(stage: gpui_kit::Div, pos: HudPosition) -> gpui_kit::Div {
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

pub(super) fn align_metal(stage: gpui_kit::Div, align: MetalHudAlignment) -> gpui_kit::Div {
    match align {
        MetalHudAlignment::TopLeft => stage.justify_start().items_start(),
        MetalHudAlignment::TopRight => stage.justify_start().items_end(),
        MetalHudAlignment::BottomLeft => stage.justify_end().items_start(),
        MetalHudAlignment::BottomRight => stage.justify_end().items_end(),
    }
}

pub(super) fn render_frametime_graph_block(
    engine_color: Hsla,
    text_color: Hsla,
    line_color: Hsla,
    minmax: SharedString,
    histogram: bool,
    scale: f32,
) -> impl IntoElement {
    let caption_px = (10.0 * scale).max(8.5);
    let plot = if histogram {
        h_flex()
            .w_full()
            .h(px(18.))
            .items_end()
            .gap(px(1.))
            .children(FRAMETIME_WAVE_TOP_PX.iter().map(|&top| {
                let h = (18.0 - top).clamp(3.0, 16.0);
                div().flex_1().h(px(h)).rounded_t(px(1.)).bg(line_color)
            }))
    } else {
        h_flex()
            .w_full()
            .h(px(18.))
            .items_start()
            .children(FRAMETIME_WAVE_TOP_PX.iter().map(|&top| {
                div()
                    .flex_1()
                    .h_full()
                    .pt(px(top))
                    .child(div().w_full().h(px(1.5)).bg(line_color))
            }))
    };
    v_flex()
        .w_full()
        .pt_1()
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_size(px(caption_px))
                        .font_bold()
                        .line_height(gpui_kit::relative(1.05))
                        .text_color(engine_color)
                        .child(SharedString::new_static("Frametime")),
                )
                .child(
                    div()
                        .text_size(px(caption_px))
                        .font_semibold()
                        .line_height(gpui_kit::relative(1.05))
                        .text_color(text_color)
                        .child(minmax),
                ),
        )
        .child(plot)
}

pub(super) fn render_frametime_wave_compact(color: Hsla, histogram: bool) -> impl IntoElement {
    if histogram {
        h_flex()
            .w(px(48.))
            .h(px(14.))
            .items_end()
            .gap(px(1.))
            .children(FRAMETIME_WAVE_TOP_PX.iter().take(16).map(|&top| {
                let h = (14.0 - (top - 2.0).max(1.0)).clamp(3.0, 12.0);
                div().flex_1().h(px(h)).rounded_t(px(1.)).bg(color)
            }))
    } else {
        h_flex().w(px(48.)).h(px(14.)).items_start().children(
            FRAMETIME_WAVE_TOP_PX.iter().take(16).map(|&top| {
                div()
                    .flex_1()
                    .h_full()
                    .pt(px((top - 2.0).max(1.0)))
                    .child(div().w_full().h(px(1.5)).bg(color))
            }),
        )
    }
}

pub(super) fn render_metal_bars(color: Hsla) -> impl IntoElement {
    h_flex().items_end().gap(px(2.)).h(px(10.)).children(
        METAL_BARS_PX
            .iter()
            .map(|&h| div().w(px(3.)).h(px(h)).rounded(px(1.)).bg(color)),
    )
}
