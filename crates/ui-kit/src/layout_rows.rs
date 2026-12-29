//! Adapt resolved logical rectangles to flex rows. Preserve empty horizontal
//! space while allowing native text and controls to grow vertically.
use gpui_kit::{
    AnyElement, Div, IntoElement as _, ParentElement as _, Styled as _, component::h_flex, div,
    rems,
};

/// Named lines are one-based. The ending line is exclusive.
pub struct Slot {
    pub columns: u16,
    pub cols: std::ops::Range<u16>,
    pub rows: std::ops::Range<u16>,
    pub inset: f32,
}

type Child = ((f32, f32, f32), bool, Option<Slot>, AnyElement);

pub fn frame(id: &str, gap: f32, x: f32, y: f32, scale: f32) -> Div {
    use gpui_kit::InteractiveElement as _;
    gpui_kit::component::v_flex()
        .debug_selector({
            let id = id.to_owned();
            move || format!("scene-{id}")
        })
        .relative()
        .min_w_0()
        .w_full()
        .gap(rems(gap * scale))
        .px(rems(x * scale))
        .py(rems(y * scale))
        .flex_shrink_0()
}

/// Children supply local x, y and width in rem, decoration flag and content.
pub fn arrange(
    mut body: Div,
    children: impl Iterator<Item = Child>,
    inset: f32,
    gap: f32,
    scale: f32,
    stack: bool,
) -> Div {
    let mut line: Option<(f32, Div)> = None;
    let mut next_x = inset;
    let mut grid = None;
    for ((x, y, width), absolute, slot, element) in children {
        if let Some(c) = slot {
            let group = grid.get_or_insert_with(|| {
                div()
                    .grid()
                    .w_full()
                    .min_w_0()
                    .grid_cols(c.columns)
                    .gap(rems(gap * scale))
            });
            group.extend([div()
                .col_start(c.cols.start as i16)
                .col_end(c.cols.end as i16)
                .row_start(c.rows.start as i16)
                .row_end(c.rows.end as i16)
                .min_w_0()
                .w(rems(width * scale))
                .ml(rems(c.inset * scale))
                .child(element)
                .into_any_element()]);
            continue;
        }
        let mut wrapper = div()
            .min_w_0()
            .flex_shrink_0()
            .w(rems(width * scale))
            .child(element);
        if absolute {
            body = body.child(
                wrapper
                    .absolute()
                    .left(rems(x * scale))
                    .top(rems(y * scale)),
            );
            continue;
        }
        if stack && y > inset {
            wrapper = wrapper.pt(rems((y - inset) * scale));
        }
        if let Some((top, _)) = &line
            && *top != y
            && let Some((_, previous)) = line.take()
        {
            body = body.child(previous);
            next_x = inset;
        }
        if x - next_x > 0.0001 {
            wrapper = wrapper.ml(rems((x - next_x) * scale));
        }
        next_x = x + width + gap;
        let (_, row) = line.get_or_insert_with(|| {
            (
                y,
                h_flex()
                    .w_full()
                    .items_start()
                    .min_w_0()
                    .gap(rems(gap * scale)),
            )
        });
        row.extend([wrapper.into_any_element()]);
    }
    if let Some(grid) = grid {
        return body.child(grid);
    }
    if let Some((_, last)) = line {
        body = body.child(last);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Context, InteractiveElement as _, IntoElement, Render, TestAppContext, Window};

    struct Sample(f32);
    impl Render for Sample {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let child = |name: &'static str, h| {
                div()
                    .debug_selector(move || name.into())
                    .w_full()
                    .h(rems(h))
                    .into_any_element()
            };
            let buttons = arrange(
                frame("stack", 0., 0., 0., 1.),
                std::iter::once(((2., self.0, 6.), false, None, child("button", 2.))),
                0.,
                0.,
                1.,
                true,
            );
            let cells = [
                (
                    (0., 0., 10.),
                    false,
                    Some(Slot {
                        columns: 3,
                        cols: 1..2,
                        rows: 1..3,
                        inset: 0.,
                    }),
                    child("left", 5.),
                ),
                (
                    (10., 0., 20.),
                    false,
                    Some(Slot {
                        columns: 3,
                        cols: 2..4,
                        rows: 1..2,
                        inset: 0.,
                    }),
                    buttons.into_any_element(),
                ),
                (
                    (10., 0., 20.),
                    false,
                    Some(Slot {
                        columns: 3,
                        cols: 2..4,
                        rows: 2..3,
                        inset: 0.,
                    }),
                    child("second", 2.),
                ),
            ];
            arrange(
                frame("grid", 0., 0., 0., 1.).w(rems(30.)),
                cells.into_iter(),
                0.,
                0.,
                1.,
                false,
            )
        }
    }

    #[gpui_kit::test]
    fn moving_a_native_stack_within_a_grid_keeps_controls_clear(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (sample, v) = cx.add_window_view(|_, _| Sample(0.));
        for y in [0., 2., 5., 0.] {
            let rem = v.update(|window, cx| {
                sample.update(cx, |s, cx| {
                    s.0 = y;
                    cx.notify();
                });
                let _ = window.draw(cx);
                f32::from(window.rem_size())
            });
            let button = v.debug_bounds("button").unwrap();
            let left = v.debug_bounds("left").unwrap();
            let second = v.debug_bounds("second").unwrap();
            assert!((f32::from(button.left() - left.right()) - 2. * rem).abs() <= 1.);
            assert!((f32::from(button.top() - left.top()) - y * rem).abs() <= 1.);
            assert!(second.top() >= button.bottom());
        }
    }
}
