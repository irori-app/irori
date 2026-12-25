//! Overlay card and frametime graph rendering for [`HudPreview`].

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_core::{HudPosition, MetalHudAlignment};

use super::HudPreview;
use super::cache::PreviewCell;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};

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

fn render_grid_col(
    cell: Option<&PreviewCell>,
    scale: f32,
    cx: &Context<HudPreview>,
    interactive: bool,
    idx: usize,
) -> Div {
    h_flex()
        .w(rems(5.6 * scale))
        .justify_end()
        .when_some(cell, |el, c| {
            el.child(metric_target(c, false, scale, cx, interactive, idx))
        })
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
        use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
        let editable = |label: Div, action: Option<super::EditLabel>| {
            if let Some(action) = action.filter(|_| cfg!(target_os = "linux")) {
                label
                    .id(match action {
                        super::EditLabel::Gpu => "edit-preview-gpu",
                        super::EditLabel::Cpu => "edit-preview-cpu",
                    })
                    .cursor_pointer()
                    .relative()
                    .group("editable-name")
                    .child(
                        div()
                            .absolute()
                            .right(gpui_kit::rems(-0.87))
                            .top_0()
                            .opacity(if self.guide_colors { 1. } else { 0. })
                            .group_hover("editable-name", |v| v.opacity(1.))
                            .child(Icon::new(IconName::Pencil).xsmall()),
                    )
                    .hover(|s| s.underline())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(action)
                    }))
                    .into_any_element()
            } else {
                label.into_any_element()
            }
        };
        let scale = if self.studio && c.horizontal && self.stage_width > 0. {
            c.font_scale * (self.stage_width / self.monitor_size.0 as f32).clamp(0.6, 1.)
        } else {
            c.font_scale
        };
        let inner = if c.minimal_fps_only {
            metric_target(
                &PreviewCell::with_unit(c.fps_only_value.clone(), "FPS", c.fps_only_color)
                    .tagged_id("fps"),
                true,
                scale,
                cx,
                self.interactive,
                0,
            )
        } else if c.minimal_fps_frametime {
            h_flex()
                .items_center()
                .gap_2()
                .child(metric_target(
                    &PreviewCell::with_unit(
                        c.fps_only_value.clone(),
                        SharedString::new_static("FPS"),
                        c.fps_only_color,
                    )
                    .tagged_id("fps"),
                    false,
                    scale,
                    cx,
                    self.interactive,
                    0,
                ))
                .child(metric_target(
                    &PreviewCell::with_unit(
                        c.frametime_value.clone(),
                        SharedString::new_static("ms"),
                        c.frametime_value_color,
                    )
                    .tagged_id("frametime"),
                    false,
                    scale,
                    cx,
                    self.interactive,
                    1,
                ))
        } else if c.horizontal {
            let segs = c.horizontal_segments.iter().enumerate().map(|(i, seg)| {
                let lbl = (!seg.label.is_empty()).then(|| {
                    editable(
                        bold_line(13. * scale, seg.label_color, seg.label.clone())
                            .max_w(rems(11. * scale))
                            .truncate(),
                        seg.edit,
                    )
                });
                h_flex()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .items_center()
                    .gap_1p5()
                    .children(lbl)
                    .children(seg.cells.iter().enumerate().map(|(j, cell)| {
                        metric_target(cell, false, scale, cx, self.interactive, i * 100 + j)
                    }))
            });
            let graph = c.show_frametime_graph.then(|| {
                render_frametime_plot(c.frametime_color, c.show_histogram, 38, None, 24., 0.)
            });
            let classic_plot = (!self.use_next && c.show_frametime_graph).then(|| {
                render_frametime_plot(c.frametime_color, c.show_histogram, 16, Some(48.), 14., 2.)
            });
            let blocks = ordered_preview(segs, classic_plot, c, scale, 1, self, cx);
            self.bar_lines(blocks, graph, scale)
        } else {
            let rows = c.grid_rows.iter().enumerate().map(|(i, row)| {
                let lbl = bold_line(14. * scale, row.label_color, row.label.clone())
                    .w(rems(7.2 * scale))
                    .max_w(rems(11. * scale))
                    .truncate();
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .child(editable(lbl, row.edit))
                    .child(render_grid_col(
                        row.col2.as_ref(),
                        scale,
                        cx,
                        self.interactive,
                        i * 2,
                    ))
                    .child(render_grid_col(
                        row.col3.as_ref(),
                        scale,
                        cx,
                        self.interactive,
                        i * 2 + 1,
                    ))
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
                    .when(!self.use_next, |v| v.child(hdr))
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
                .children(ordered_preview(rows, graph, c, scale, 0, self, cx))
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
            .when(
                self.guide_colors && (c.minimal_fps_only || c.minimal_fps_frametime),
                |v| v.border_1().border_color(cx.theme().primary),
            )
            .child(inner.opacity(c.alpha))
    }

    fn bar_lines(&self, blocks: Vec<gpui_kit::AnyElement>, graph: Option<Div>, scale: f32) -> Div {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::component::scroll::ScrollableElement as _;
        let c = &self.cache;
        let line = || h_flex().flex_shrink_0().items_center().gap(px(12. * scale));
        let mut lines = v_flex().gap_1().flex_shrink_0();
        let mut current = line();
        for (idx, block) in blocks.into_iter().enumerate() {
            if c.bar_breaks.contains(&idx) {
                lines = lines.child(current);
                current = line();
            }
            current = current.child(block);
        }
        let lines = lines
            .child(current)
            .when(self.use_next, |d| d.children(graph));
        if self.studio {
            div().max_w(gpui_kit::relative(1.)).child(
                div()
                    .id("hud-bar-scroll")
                    .child(lines)
                    .overflow_x_scrollbar(),
            )
        } else {
            lines
        }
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

fn metric_target(
    cell: &PreviewCell,
    large: bool,
    scale: f32,
    cx: &Context<HudPreview>,
    interactive: bool,
    idx: usize,
) -> Div {
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
    let field = cell.field;
    let content = render_metric_cell(cell, large, scale);
    if !interactive {
        return content;
    }
    div().child(
        div()
            .id(("hud-value", idx))
            .debug_selector(move || format!("hud-value-{idx}").into())
            .cursor_pointer()
            .rounded_sm()
            .relative()
            .group("editable-number")
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(gpui_kit::px(1.))
                    .bg(cell.color)
                    .opacity(0.)
                    .group_hover("editable-number", |v| v.opacity(1.)),
            )
            .hover(|v| v.bg(gpui_kit::hsla(0., 0., 1., 0.18)))
            .child(content)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(super::DirectEdit::Value(field));
            })),
    )
}
fn render_metric_cell(cell: &PreviewCell, large: bool, scale: f32) -> Div {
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

// Insert free-standing elements at their group's boundary, before wrapping.
fn ordered_preview(
    rows: impl Iterator<Item = Div>,
    graph: Option<impl IntoElement>,
    c: &super::cache::CachedPreview,
    scale: f32,
    axis: usize,
    preview: &HudPreview,
    cx: &Context<HudPreview>,
) -> Vec<gpui_kit::AnyElement> {
    use super::{DirectEdit, MoveReading};
    use gpui_kit::{
        AppContext as _, Empty, InteractiveElement as _, StatefulInteractiveElement as _,
    };
    let mut ids = c.inserts.ids[axis].clone();
    let mut result: Vec<_> = rows.map(IntoElement::into_any_element).collect();
    let extras = c.inserts.extras[axis];
    let plot = c.inserts.graph[axis];
    if !c.extras.is_empty() {
        ids.insert(extras, 3);
        result.insert(
            extras,
            h_flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .children(render_extra_chips(&c.extras, scale))
                .into_any_element(),
        );
    }
    if let Some(graph) = graph {
        ids.insert(plot + usize::from(!c.extras.is_empty() && extras < plot), 6);
        result.insert(
            plot + usize::from(!c.extras.is_empty() && extras < plot),
            graph.into_any_element(),
        );
    }
    if !preview.interactive {
        return result;
    }
    use irori_ui::style::KeyboardFocusable as _;
    let owner = cx.entity_id();
    let cx_primary = cx.theme().primary;
    let mut blocks: Vec<(u8, Div)> = Vec::new();
    for (index, (row, id)) in result.into_iter().zip(ids).enumerate() {
        let block = match id {
            6 if !preview.use_next => 2,
            4 | 5 if !preview.profile.ungrouped => id - 4,
            _ => id,
        };
        if blocks.last().is_none_or(|(last, _)| *last != block) {
            let container = if axis == 0 {
                v_flex().w_full().gap(px(1.))
            } else {
                h_flex().items_center().flex_shrink_0().gap_2()
            };
            blocks.push((block, container));
        }
        if let Some((_, container)) = blocks.last_mut() {
            let child = div()
                .id(("reading-cell", index))
                .child(row)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(DirectEdit::Color(id));
                }))
                .into_any_element();
            *container = std::mem::replace(container, div()).child(child);
        }
    }
    let keys: Vec<_> = blocks.iter().map(|(id, _)| *id).collect();
    blocks
        .into_iter()
        .enumerate()
        .map(|(i, (id, row))| {
            if id == 6 {
                return row.into_any_element();
            }
            let before = i.checked_sub(1).map(|n| keys[n]);
            let after = keys.get(i + 1).copied().filter(|n| *n != 6);
            div()
                .id(("hud-reading", i))
                .flex_shrink_0()
                .debug_selector(move || format!("hud-reading-{i}").into())
                .rounded_sm()
                .cursor_grab()
                .keyboard_focusable(cx)
                .on_key_down(
                    cx.listener(move |_, event: &gpui_kit::KeyDownEvent, _, cx| {
                        let target = match event.keystroke.key.as_str() {
                            "up" | "left" => before,
                            "down" | "right" => after,
                            _ => None,
                        };
                        if let Some(target) = target {
                            cx.stop_propagation();
                            cx.emit(DirectEdit::Move(id, target));
                        }
                    }),
                )
                .hover(move |v| v.bg(cx_primary.opacity(0.14)))
                .relative()
                .group("reading-grip")
                .when(preview.guide_colors || preview.order_flash.is_some(), |v| {
                    v.bg(cx.theme().primary.opacity(0.17))
                })
                .child(row)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(rems(-0.67))
                        .opacity(if preview.order_flash.is_some() {
                            1.
                        } else {
                            0.
                        })
                        .group_hover("reading-grip", |v| v.opacity(1.))
                        .child(Icon::new(IconName::GripVertical).xsmall()),
                )
                .drag_over::<MoveReading>(move |s, src, _, cx| {
                    if src.0 != owner || src.2 == i {
                        return s;
                    }
                    let style = s
                        .bg(cx.theme().drop_target)
                        .border_color(cx.theme().primary);
                    if src.2 < i {
                        style.border_b_2()
                    } else {
                        style.border_t_2()
                    }
                })
                .on_drag(MoveReading(owner, id, i), |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| Empty)
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(DirectEdit::Color(id));
                }))
                .on_drop(cx.listener(move |_, src: &MoveReading, _, cx| {
                    if src.0 == owner && src.1 != id {
                        cx.emit(DirectEdit::Move(src.1, id));
                    }
                }))
                .into_any_element()
        })
        .collect()
}
