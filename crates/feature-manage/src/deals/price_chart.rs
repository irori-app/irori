//! Native GPUI 12-month price history area/line chart rendered via `canvas` +
//! `PathBuilder` (zero external charting crates, zero idle animations).

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Bounds, Corners, IntoElement, ParentElement as _, PathBuilder, Pixels, Size,
    Styled as _, canvas, div, fill, point, px, rems,
};
use irori_extras::discounts::{self, PriceHistoryPoint};
use irori_ui::i18n::t_args;
use irori_ui::surface::surface_inset;

/// Render the 12-month price history sparkline card when at least 2 points are
/// available. Returns `None` when no history series exists so callers can show
/// a clean fallback link instead of an empty box.
pub(super) fn render_price_history_chart(
    points: &[PriceHistoryPoint],
    currency: &str,
    is_at_low_now: bool,
    cx: &App,
) -> Option<AnyElement> {
    if points.len() < 2 {
        return None;
    }
    let min_cents = points.iter().map(|p| p.price_cents).min()?;
    let max_cents = points.iter().map(|p| p.price_cents).max()?;
    let current_cents = points.last().map(|p| p.price_cents).unwrap_or(min_cents);

    let min_label = discounts::format_money(min_cents as f64 / 100.0, currency);
    let cur_label = discounts::format_money(current_cents as f64 / 100.0, currency);

    let (primary, success, muted, grid, panel_bg, mono) = {
        let theme = cx.theme();
        (
            theme.primary,
            theme.success,
            theme.muted_foreground,
            theme.border.opacity(0.55),
            theme.background,
            theme.mono_font_family.clone(),
        )
    };

    let values: Vec<u64> = points.iter().map(|p| p.price_cents).collect();
    let month_labels: Vec<String> = {
        let n = points.len();
        let step = (n / 5).max(1);
        let mut labels = Vec::new();
        let mut idx = 0;
        while idx < n {
            labels.push(points[idx].month.clone());
            idx += step;
        }
        if let Some(last) = points.last()
            && labels.last().map(String::as_str) != Some(last.month.as_str())
        {
            labels.push(last.month.clone());
        }
        labels
    };

    let low_caption = if is_at_low_now {
        t_args("manage.deals.chart.low_today", &[("price", &min_label)])
    } else {
        t_args("manage.deals.chart.low_value", &[("price", &min_label)])
    };

    let chart_canvas = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let w: f32 = bounds.size.width.into();
            let h: f32 = bounds.size.height.into();
            if w <= 8.0 || h <= 8.0 || values.len() < 2 {
                return;
            }
            let x0: f32 = bounds.origin.x.into();
            let y0: f32 = bounds.origin.y.into();
            let pad_x = 5.0_f32;
            let pad_y = 8.0_f32;
            let inner_w = (w - pad_x * 2.0).max(1.0);
            let inner_h = (h - pad_y * 2.0).max(1.0);
            let span = (max_cents.saturating_sub(min_cents)).max(1) as f32;

            // Subtle horizontal gridlines
            for frac in [0.25_f32, 0.6_f32] {
                let gy = y0 + h * frac;
                let mut g = PathBuilder::stroke(px(1.0));
                g.move_to(point(px(x0), px(gy)));
                g.line_to(point(px(x0 + w), px(gy)));
                if let Ok(path) = g.build() {
                    window.paint_path(path, grid);
                }
            }

            // Dashed historical-low reference line
            let low_y = y0 + pad_y + inner_h;
            let mut ref_line = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(4.0)]);
            ref_line.move_to(point(px(x0), px(low_y)));
            ref_line.line_to(point(px(x0 + w), px(low_y)));
            if let Ok(path) = ref_line.build() {
                window.paint_path(path, success.opacity(0.5));
            }

            let coords: Vec<(f32, f32)> = values
                .iter()
                .enumerate()
                .map(|(i, &cents)| {
                    let t = i as f32 / (values.len() - 1) as f32;
                    let x = x0 + pad_x + t * inner_w;
                    let norm = (cents.saturating_sub(min_cents) as f32 / span).clamp(0.0, 1.0);
                    let y = y0 + pad_y + (1.0 - norm) * inner_h;
                    (x, y)
                })
                .collect();

            // Area fill
            if let Some(&(first_x, first_y)) = coords.first()
                && let Some(&(last_x, _)) = coords.last()
            {
                let mut area = PathBuilder::fill();
                area.move_to(point(px(first_x), px(first_y)));
                for &(cx_p, cy_p) in &coords[1..] {
                    area.line_to(point(px(cx_p), px(cy_p)));
                }
                area.line_to(point(px(last_x), px(y0 + h)));
                area.line_to(point(px(first_x), px(y0 + h)));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, primary.opacity(0.22));
                }
            }

            // Main price curve
            if let Some(&(first_x, first_y)) = coords.first() {
                let mut line = PathBuilder::stroke(px(2.0));
                line.move_to(point(px(first_x), px(first_y)));
                for &(cx_p, cy_p) in &coords[1..] {
                    line.line_to(point(px(cx_p), px(cy_p)));
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, primary);
                }
            }

            // Current-price endpoint dot
            if let Some(&(lx, ly)) = coords.last() {
                let outer_r = 4.5_f32;
                let outer_bounds = Bounds::new(
                    point(px(lx - outer_r), px(ly - outer_r)),
                    Size::new(px(outer_r * 2.0), px(outer_r * 2.0)),
                );
                window.paint_quad(
                    fill(outer_bounds, panel_bg).corner_radii(Corners::all(px(outer_r))),
                );
                let inner_r = 3.2_f32;
                let inner_bounds = Bounds::new(
                    point(px(lx - inner_r), px(ly - inner_r)),
                    Size::new(px(inner_r * 2.0), px(inner_r * 2.0)),
                );
                window.paint_quad(
                    fill(inner_bounds, primary).corner_radii(Corners::all(px(inner_r))),
                );
            }
        },
    )
    .w_full()
    .h(rems(5.2));

    Some(
        surface_inset(cx)
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(success)
                            .truncate()
                            .child(low_caption),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .font_bold()
                            .text_color(primary)
                            .flex_shrink_0()
                            .child(cur_label),
                    ),
            )
            .child(chart_canvas)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .children(month_labels.into_iter().map(|m| {
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(muted)
                            .child(m)
                    })),
            )
            .into_any_element(),
    )
}
