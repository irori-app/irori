//! Navigate the mounted controls of one desktop zone without walking Tab order.

use gpui_kit::{Bounds, FocusHandle, Pixels, Window, px};

use super::{Direction, WindowZones, ZoneSlot, slot_of};

type Rect = Bounds<Pixels>;

pub(super) enum Step {
    Unmeasured,
    Edge,
    Move(FocusHandle, Option<Pixels>),
}

pub(super) fn step(dir: Direction, slot: ZoneSlot, zones: &WindowZones, window: &Window) -> Step {
    let Some(from) = window.focused_tab_bounds() else {
        return Step::Unmeasured;
    };
    let anchor = zones.vertical_x.filter(|_| {
        zones.last_focused[slot.index()]
            .as_ref()
            .is_some_and(|h| h.is_focused(window))
    });
    choose(dir, from, anchor, window.tab_stop_bounds(), |h| {
        slot_of(h, &zones.containers, window) == Some(slot)
    })
}

pub(super) fn modal(
    dir: Direction,
    anchor: Option<Pixels>,
    trap: &FocusHandle,
    window: &Window,
) -> Step {
    let Some(from) = window.focused_tab_bounds() else {
        let mut stops = window
            .tab_stop_bounds()
            .filter(|(h, _)| trap.contains(h, window));
        // The modal container gets initial focus when there is no default button.
        let first = if matches!(dir, Direction::Left | Direction::Up) {
            stops.next_back()
        } else {
            stops.next()
        };
        return first.map_or(Step::Edge, |(h, _)| Step::Move(h.clone(), None));
    };
    choose(dir, from, anchor, window.tab_stop_bounds(), |h| {
        trap.contains(h, window)
    })
}

fn choose<'a>(
    dir: Direction,
    from: Rect,
    anchor: Option<Pixels>,
    candidates: impl DoubleEndedIterator<Item = (&'a FocusHandle, Rect)> + Clone,
    accepts: impl Fn(&FocusHandle) -> bool,
) -> Step {
    let (target, x) = match dir {
        Direction::Up | Direction::Down => {
            let x = anchor.unwrap_or_else(|| from.center().x);
            let target = vertical(from, x, dir == Direction::Down, candidates, |h| accepts(h));
            (target, Some(x))
        }
        Direction::Left | Direction::Right => {
            let target = horizontal(from, dir == Direction::Right, candidates, |h| accepts(h));
            (target, None)
        }
    };
    target.map_or(Step::Edge, |handle| Step::Move(handle.clone(), x))
}

// The first far edge bounds the next row. A taller control in that row may
// start earlier than its neighbours. A closer column two rows away must lose.
fn vertical<T>(
    from: Rect,
    x: Pixels,
    down: bool,
    candidates: impl DoubleEndedIterator<Item = (T, Rect)> + Clone,
    accepts: impl Fn(&T) -> bool,
) -> Option<T> {
    let ahead = candidates.filter_map(|(item, b)| {
        let (near, far) = if down {
            (b.top() - from.bottom(), b.bottom() - from.bottom())
        } else {
            (from.top() - b.bottom(), from.top() - b.top())
        };
        (near >= px(0.)).then_some((item, b, near, far))
    });
    // A zone check walks the dispatch tree. Only inspect potential improvements
    // to the first row boundary, then controls intersecting that row.
    // Scan from the likely nearest end for each direction. Resolve ties in
    // original paint order in the second pass, even on an irregular layout.
    let boundary = |end: Option<Pixels>, (item, _, _, far): (T, Rect, Pixels, Pixels)| {
        if end.is_none_or(|best| far < best) && accepts(&item) {
            Some(far)
        } else {
            end
        }
    };
    let end = if down {
        ahead.clone().fold(None, boundary)
    } else {
        ahead.clone().rfold(None, boundary)
    }?;
    ahead
        .filter(|(item, _, near, _)| *near < end && accepts(item))
        .min_by_key(|(_, b, near, _)| {
            let gap = (x - x.clamp(b.left(), b.right())).abs();
            (gap, (x - b.center().x).abs(), *near)
        })
        .map(|(item, ..)| item)
}

// Require a shared row. At its ends the existing zone router owns Left/Right.
fn horizontal<T>(
    from: Rect,
    right: bool,
    candidates: impl Iterator<Item = (T, Rect)>,
    accepts: impl Fn(&T) -> bool,
) -> Option<T> {
    candidates
        .filter_map(|(item, b)| {
            let gap = if right {
                b.left() - from.right()
            } else {
                from.left() - b.right()
            };
            let overlap = from.bottom().min(b.bottom()) - from.top().max(b.top());
            (gap >= px(0.) && overlap >= from.size.height.min(b.size.height) * 0.5).then_some((
                item,
                gap,
                (b.center().y - from.center().y).abs(),
            ))
        })
        .filter(|(item, ..)| accepts(item))
        .min_by_key(|(_, gap, dy)| (*gap, *dy))
        .map(|(item, ..)| item)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, size};

    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn vertical_uses_the_next_row_even_when_paint_order_and_heights_differ() {
        let origin = rect(100., 0., 80., 40.);
        let items = [
            (0, rect(100., 100., 80., 32.)),
            (1, rect(200., 0., 80., 40.)),
            (2, rect(0., 44., 80., 48.)),
            (3, rect(90., 52., 100., 32.)),
        ];
        let x = origin.center().x;
        assert_eq!(
            vertical(origin, x, true, items.into_iter(), |_| true),
            Some(3)
        );
        assert_eq!(
            vertical(origin, x, false, items.into_iter(), |_| true),
            None
        );
        assert_eq!(
            horizontal(origin, true, items.into_iter(), |_| true),
            Some(1)
        );
        assert_eq!(horizontal(origin, false, items.into_iter(), |_| true), None);
    }

    #[test]
    fn vertical_prefers_a_wide_control_under_the_column_over_a_nearer_center() {
        let origin = rect(300., 80., 40., 40.);
        let row = [(0, rect(0., 0., 340., 40.)), (1, rect(350., 0., 40., 40.))];
        let target = vertical(origin, origin.center().x, false, row.into_iter(), |_| true);
        assert_eq!(target, Some(0));
    }

    #[test]
    fn regular_grid_checks_zone_membership_only_for_the_adjacent_row() {
        let items = (0..600).map(|i| {
            let bounds = rect((i % 6) as f32 * 50., (i / 6) as f32 * 50., 40., 40.);
            (i, bounds)
        });
        let origin = rect(150., 2500., 40., 40.);
        for (down, expected) in [(false, 297), (true, 309)] {
            let calls = std::cell::Cell::new(0);
            let target = vertical(origin, origin.center().x, down, items.clone(), |_| {
                calls.set(calls.get() + 1);
                true
            });
            assert_eq!(target, Some(expected));
            assert!(calls.get() <= 7);
        }
    }

    #[test]
    fn a_closer_row_in_another_zone_cannot_mask_the_real_target() {
        let from = rect(0., 0., 50., 20.);
        let items = [
            (1, rect(0., 25., 50., 20.)),
            (2, rect(80., 50., 50., 20.)),
            (3, rect(0., 75., 50., 20.)),
        ];
        let target = vertical(from, from.center().x, true, items.into_iter(), |h| *h != 1);
        assert_eq!(target, Some(2));
    }
}
