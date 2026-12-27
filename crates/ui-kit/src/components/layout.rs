//! Backend-free layout primitives, typography helpers, and responsive grids.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Div, FocusHandle, Hsla, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, ParentElement as _, Pixels, SharedString, Styled as _, Window, canvas, div,
    linear_color_stop, linear_gradient, px, rems,
};

use super::section_card::divided_stack;
use crate::focus_zones::handle_grid_arrow;
use crate::surface::{hairline_color, surface, surface_box};

/// Gap between cards in a [`card_grid`] (`gap_4`), in rem.
const CARD_GAP_REM: f32 = 1.;
/// Columns a [`card_grid`] uses before its width is known.
const DEFAULT_COLUMNS: u16 = 3;

/// A flat hairline-bordered tonal surface for one object (a store, deal card,
/// or active download), reserving elevation shadows for floating overlays.
pub fn card(cx: &App) -> Div {
    surface(cx).relative().overflow_hidden()
}

/// Full-width horizontal flex row with centered items and space-between layout.
pub fn row_between() -> Div {
    h_flex().w_full().items_center().justify_between()
}

/// Extra-small muted text element.
pub fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Small muted text element.
pub fn muted_sm(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Extra-small semibold muted section heading.
pub fn heading_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    muted_xs(text, cx).font_semibold()
}

/// Small semibold truncated title text.
pub fn title_sm(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .font_semibold()
        .truncate()
        .child(text.into())
}

/// Full-bleed directional linear gradient scrim overlay from stop `0.0` to `stop_end`.
pub fn scrim_overlay(angle: f32, from: Hsla, to: Hsla, stop_end: f32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        angle,
        linear_color_stop(from, 0.),
        linear_color_stop(to, stop_end),
    ))
}

/// Surface-bordered vertical list with 1 px hairline dividers between rows.
pub fn divided_list(rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    surface_box(cx)
        .w_full()
        .overflow_hidden()
        .child(divided_stack(rows, cx))
        .into_any_element()
}

/// Shared hairline-bordered tonal filter toolbar strip.
pub fn filter_toolbar_bar(cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(t.radius_lg)
        .bg(t.secondary.opacity(0.60))
        .border_1()
        .border_color(hairline_color(cx))
}

/// Columns of tiles at least `min_item` rem wide with `gap_rem` between them
/// that fit inside `available` rem, clamped to `[1, max_columns]`.
pub fn grid_columns(available: f32, min_item: f32, gap_rem: f32, max_columns: u16) -> u16 {
    let cap = max_columns.max(1);
    let fit = ((available + gap_rem) / (min_item + gap_rem)).floor();
    fit.clamp(1., f32::from(cap)) as u16
}

fn card_columns(available: f32, min_card: f32, max_columns: u16) -> u16 {
    grid_columns(available, min_card, CARD_GAP_REM, max_columns)
}

/// Layout parameters for [`responsive_grid`].
#[derive(Clone, Copy)]
pub struct GridSpec {
    pub min_item: f32,
    pub gap_rem: f32,
    pub default_columns: u16,
    pub max_columns: u16,
    pub equal_rows: bool,
}

/// Responsive self-measuring grid supporting configurable gap, fallback column
/// count, and equal vs natural row heights.
pub fn responsive_grid(
    width: &Rc<Cell<Pixels>>,
    spec: GridSpec,
    items: Vec<AnyElement>,
    window: &Window,
) -> Div {
    let cap = spec.max_columns.max(1);
    let measured = width.get();
    let columns = if measured > px(0.) {
        grid_columns(
            measured / window.rem_size(),
            spec.min_item,
            spec.gap_rem,
            cap,
        )
    } else {
        spec.default_columns.min(cap)
    };
    let rows = items.len().div_ceil(usize::from(columns)).max(1);
    let row_count = u16::try_from(rows).unwrap_or(u16::MAX);
    let width = width.clone();
    let mut grid = div()
        .w_full()
        .grid()
        .grid_cols(columns)
        .gap(rems(spec.gap_rem));
    grid = if spec.equal_rows {
        // Fractional rows share the tallest card's height.
        grid.grid_rows_min_content(row_count)
    } else {
        grid.grid_rows_max_content(row_count).items_start()
    };
    div()
        .relative()
        .w_full()
        .child(
            canvas(
                move |bounds, window, _| {
                    // refresh() is ignored during prepaint. Recompute columns on
                    // the next frame only when this grid's measured width changes.
                    if width.replace(bounds.size.width) != bounds.size.width {
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(grid.children(items))
}

fn card_grid_inner(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    equal_rows: bool,
    window: &Window,
) -> Div {
    responsive_grid(
        width,
        GridSpec {
            min_item: min_card,
            gap_rem: CARD_GAP_REM,
            default_columns: DEFAULT_COLUMNS,
            max_columns,
            equal_rows,
        },
        cards,
        window,
    )
}

/// Cards in equal columns that fill the width, with every row as tall as the
/// tallest card, so cards line up whatever their text. `width` keeps the
/// grid's last laid-out width; the grid renders again when it changes.
pub fn card_grid(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_capped(width, min_card, u16::MAX, cards, window)
}

/// Like [`card_grid`], but caps the column count at `max_columns` so cards stay
/// comfortable on wide monitors.
pub fn card_grid_capped(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_inner(width, min_card, max_columns, cards, true, window)
}

/// Like [`card_grid_capped`], but sizes each row to its own tallest card so a
/// tall card in one row does not leave empty space in other rows.
pub fn card_grid_natural_rows(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_inner(width, min_card, max_columns, cards, false, window)
}

/// Current column count for a card grid backed by `width`.
pub fn card_grid_columns(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    window: &Window,
) -> usize {
    let cap = max_columns.max(1);
    let measured = width.get();
    let cols = if measured > px(0.) {
        card_columns(measured / window.rem_size(), min_card, cap)
    } else {
        DEFAULT_COLUMNS.min(cap)
    };
    usize::from(cols.max(1))
}

/// Attach 2D arrow-key focus navigation across `handles` laid out in `cols`
/// columns. Leaves outer edges (such as `Left` on column 0) unhandled so
/// [`crate::focus_zones`] can jump to an adjacent column.
pub fn with_grid_arrows(
    el: Div,
    handles: Vec<FocusHandle>,
    cols: usize,
    focus_first_child: bool,
) -> Div {
    el.on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if handle_grid_arrow(
            &event.keystroke.key,
            &handles,
            cols,
            focus_first_child,
            window,
            cx,
        ) {
            cx.stop_propagation();
        }
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Context, IntoElement, Render, TestAppContext};

    use super::*;

    struct GridHarness {
        width: Rc<Cell<Pixels>>,
        outer_rem: f32,
    }

    impl Render for GridHarness {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cards = ["grid-a", "grid-b"].map(|id| {
                div()
                    .debug_selector(move || id.into())
                    .h(rems(1.))
                    .into_any_element()
            });
            div()
                .w(rems(self.outer_rem))
                .child(card_grid(&self.width, 12., cards.into(), window))
        }
    }

    #[gpui_kit::test]
    fn changing_grid_width_requests_a_frame_and_reflows_without_input(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (grid, vcx) = cx.add_window_view(|_, _| GridHarness {
            width: Rc::new(Cell::new(px(0.))),
            outer_rem: 32.,
        });
        for (width, stacked) in [(14., true), (32., false)] {
            vcx.update(|w, cx| {
                w.simulate_next_frame(cx);
                grid.update(cx, |this, cx| {
                    this.outer_rem = width;
                    cx.notify();
                });
            });
            vcx.update(|w, cx| {
                let _ = w.draw(cx);
                assert!(
                    w.simulate_next_frame(cx) > 0,
                    "changed width must schedule a redraw"
                );
            });
            vcx.update(|w, cx| {
                let _ = w.draw(cx);
                assert_eq!(w.simulate_next_frame(cx), 0, "stable width stops redrawing");
            });
            let a = vcx.debug_bounds("grid-a").expect("first card");
            let b = vcx.debug_bounds("grid-b").expect("second card");
            assert_eq!(b.origin.y > a.origin.y, stacked);
        }
    }

    #[test]
    fn card_columns_fill_the_width() {
        assert_eq!(card_columns(0., 17., u16::MAX), 1);
        assert_eq!(card_columns(17., 17., u16::MAX), 1);
        assert_eq!(card_columns(35., 17., u16::MAX), 2);
        assert_eq!(card_columns(89., 17., u16::MAX), 5);
        assert_eq!(card_columns(61.9, 20., u16::MAX), 2);
        assert_eq!(card_columns(62., 20., u16::MAX), 3);
        assert_eq!(card_columns(120., 20., 3), 3);
        assert_eq!(card_columns(120., 22., 2), 2);
    }
}
