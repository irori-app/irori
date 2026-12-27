//! 12-month price history canvas chart for the deals comparison panel.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Corners, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathBuilder, Pixels, Size as GpuiSize, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, fill, point, px, rems,
};
use irori_extras::discounts::{PriceHistoryPoint, format_money};
use irori_ui::i18n::t_args;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use crate::common::row_between;

use super::sections::mono_xs;

const CHART_PAD: f32 = 5.;

pub(super) fn nearest_month(x: f32, width: f32, count: usize) -> Option<usize> {
    if count < 2 || width <= 2. * CHART_PAD {
        return None;
    }
    let t = ((x - CHART_PAD) / (width - 2. * CHART_PAD)).clamp(0., 1.);
    Some((t * (count - 1) as f32).round() as usize)
}

fn paint_chart(
    bounds: Bounds<Pixels>,
    values: &[u64],
    hovered: Option<usize>,
    (min_cents, max_cents): (u64, u64),
    c: UiColors,
    window: &mut Window,
) {
    let (w, h): (f32, f32) = (bounds.size.width.into(), bounds.size.height.into());
    if w <= 8.0 || h <= 8.0 || values.len() < 2 {
        return;
    }
    let (x0, y0): (f32, f32) = (bounds.origin.x.into(), bounds.origin.y.into());
    let (pad_x, pad_y) = (CHART_PAD, 8.0_f32);
    let (inner_w, inner_h) = ((w - pad_x * 2.0).max(1.0), (h - pad_y * 2.0).max(1.0));
    let span = max_cents.saturating_sub(min_cents).max(1) as f32;

    for (y, dashed, color) in [
        (y0 + h * 0.25, false, c.border.opacity(0.55)),
        (y0 + h * 0.6, false, c.border.opacity(0.55)),
        (y0 + pad_y + inner_h, true, c.success.opacity(0.5)),
    ] {
        let mut pb = PathBuilder::stroke(px(1.0));
        if dashed {
            pb = pb.dash_array(&[px(4.0), px(4.0)]);
        }
        pb.move_to(point(px(x0), px(y)));
        pb.line_to(point(px(x0 + w), px(y)));
        if let Ok(path) = pb.build() {
            window.paint_path(path, color);
        }
    }

    let coords: Vec<(f32, f32)> = values
        .iter()
        .enumerate()
        .map(|(i, &cents)| {
            let t = i as f32 / (values.len() - 1) as f32;
            let norm = (cents.saturating_sub(min_cents) as f32 / span).clamp(0.0, 1.0);
            (
                x0 + pad_x + t * inner_w,
                y0 + pad_y + (1.0 - norm) * inner_h,
            )
        })
        .collect();

    if let (Some(&(fx, fy)), Some(&(lx, ly))) = (coords.first(), coords.last()) {
        let (mut area, mut line) = (PathBuilder::fill(), PathBuilder::stroke(px(2.0)));
        area.move_to(point(px(fx), px(fy)));
        line.move_to(point(px(fx), px(fy)));
        for &(cx_p, cy_p) in coords.get(1..).unwrap_or(&[]) {
            area.line_to(point(px(cx_p), px(cy_p)));
            line.line_to(point(px(cx_p), px(cy_p)));
        }
        area.line_to(point(px(lx), px(y0 + h)));
        area.line_to(point(px(fx), px(y0 + h)));
        area.close();
        if let Ok(path) = area.build() {
            window.paint_path(path, c.primary.opacity(0.22));
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, c.primary);
        }
        let active = hovered.and_then(|i| coords.get(i));
        let &(lx, ly) = active.unwrap_or(&(lx, ly));
        if active.is_some() {
            window.paint_quad(fill(
                Bounds::new(point(px(lx), px(y0)), GpuiSize::new(px(1.), px(h))),
                c.primary.opacity(0.55),
            ));
        }
        for (r, color) in [(4.5_f32, c.bg), (3.2_f32, c.primary)] {
            let b = Bounds::new(
                point(px(lx - r), px(ly - r)),
                GpuiSize::new(px(r * 2.), px(r * 2.)),
            );
            window.paint_quad(fill(b, color).corner_radii(Corners::all(px(r))));
        }
    }
}

pub(super) fn render_price_history_chart(
    points: &[PriceHistoryPoint],
    currency: &str,
    is_at_low_now: bool,
    hover: Rc<Cell<Option<usize>>>,
    cx: &App,
) -> Option<AnyElement> {
    if points.len() < 2 {
        return None;
    }
    let min_cents = points.iter().map(|p| p.price_cents).min()?;
    let max_cents = points.iter().map(|p| p.price_cents).max()?;
    let cur_cents = points.last().map_or(min_cents, |p| p.price_cents);
    let (min_lbl, cur_lbl) = (
        format_money(min_cents as f64 / 100.0, currency),
        format_money(cur_cents as f64 / 100.0, currency),
    );
    let c = UiColors::of(cx);
    let values: Vec<u64> = points.iter().map(|p| p.price_cents).collect();
    let step = (points.len() / 5).max(1);
    let mut months: Vec<String> = (0..points.len())
        .step_by(step)
        .filter_map(|i| points.get(i).map(|p| p.month.clone()))
        .collect();
    if let Some(last) = points.last()
        && months.last().map(String::as_str) != Some(last.month.as_str())
    {
        months.push(last.month.clone());
    }
    let low_caption = if is_at_low_now {
        t_args("manage.deals.chart.low_today", &[("price", &min_lbl)])
    } else {
        t_args("manage.deals.chart.low_value", &[("price", &min_lbl)])
    };
    let count = points.len();
    let selected = hover.get().filter(|&i| i < count);
    let focused = selected.and_then(|i| points.get(i));
    let caption = focused.map_or(low_caption, |p| format!("{} {}", p.month, p.year).into());
    let price = focused.map_or(cur_lbl, |p| {
        format_money(p.price_cents as f64 / 100., currency)
    });
    let rect = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let hit = rect.clone();
    let on_move = hover.clone();
    let chart_canvas = div()
        .id("deals-chart")
        .debug_selector(|| "deals-chart".into())
        .w_full()
        .h(rems(4.2))
        .on_mouse_move(move |event, window, _| {
            let bounds = hit.get();
            let index = nearest_month(
                (event.position.x - bounds.origin.x).into(),
                bounds.size.width.into(),
                count,
            );
            if on_move.replace(index) != index {
                window.refresh();
            }
        })
        .on_hover(move |inside, window, _| {
            if !*inside && hover.take().is_some() {
                window.refresh();
            }
        })
        .child(
            canvas(
                move |bounds, _, _| rect.set(bounds),
                move |bounds, _, w, _| {
                    paint_chart(bounds, &values, selected, (min_cents, max_cents), c, w)
                },
            )
            .size_full(),
        );
    Some(
        surface_inset(cx)
            .rounded(cx.theme().radius_lg)
            .p_3()
            .gap_2()
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.success)
                            .truncate()
                            .when_some(focused, |el, p| {
                                el.debug_selector(|| {
                                    format!("chart-sample-{}-{}-{}", p.month, p.year, p.price_cents)
                                })
                            })
                            .child(caption),
                    )
                    .when(selected.is_some() || min_cents != cur_cents, |row| {
                        row.child(
                            mono_xs(price, cx)
                                .font_bold()
                                .text_color(c.primary)
                                .flex_shrink_0(),
                        )
                    }),
            )
            .child(chart_canvas)
            .child(
                h_flex().w_full().justify_between().children(
                    months
                        .into_iter()
                        .map(|m| mono_xs(m, cx).text_color(c.muted)),
                ),
            )
            .into_any_element(),
    )
}
