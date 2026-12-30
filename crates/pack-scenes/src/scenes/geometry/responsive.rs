//! Resolve decorations after measuring the content. A missing pivot equals
//! the anchor, so v1 still uses the percentage of the remaining space.
use super::*;

impl Style {
    pub fn pinned_axis(self, vertical: bool, reference: f32, extent: f32) -> f32 {
        let anchor = self.position_percent(vertical);
        let (pivot, shift, delta) = if vertical {
            (self.pivot_y, self.shift_y, self.offset_y)
        } else {
            (self.pivot_x, self.shift_x, self.offset_x)
        };
        let origin = match pivot {
            None => (reference - extent) * (f32::from(anchor) / 100.),
            Some(p) => (reference * f32::from(anchor) - extent * f32::from(p)) / 100.,
        };
        origin + reference * f32::from(shift.unwrap_or(0)) / 100. + delta.unwrap_or(0.)
    }
}

pub(super) fn pin(style: Style, mut rect: Rect, parent: Rect, target: Rect) -> Rect {
    let x = target.x + style.pinned_axis(false, target.width, rect.width);
    let y = target.y + style.pinned_axis(true, target.height, rect.height);
    rect.x = x.clamp(parent.x, parent.x + (parent.width - rect.width).max(0.));
    rect.y = y.clamp(parent.y, parent.y + (parent.height - rect.height).max(0.));
    rect
}

pub(super) fn tracks(width: f32, gap: f32, minimum: f32, maximum: usize) -> usize {
    (((width + gap) / (minimum + gap)).floor() as usize).clamp(1, maximum)
}

impl<'a, F: Fn(Kind, f32) -> f32> Solver<'a, '_, F> {
    pub(super) fn grid(
        &mut self,
        children: &[Chosen<'a>],
        parent: Chosen<'a>,
        area: Rect,
        depth: u8,
        count: usize,
    ) -> Option<(f32, bool)> {
        let gap = parent.style.gap.unwrap_or(0.75);
        let mut columns = tracks(area.width, gap, parent.style.cell_min.unwrap_or(4.), count);
        if parent
            .style
            .stack_below_rem
            .is_some_and(|v| area.width < f32::from(v))
        {
            columns = 1;
        }
        let unit = (area.width + gap) / columns as f32;
        let mut used = 0;
        let mut top = 0.;
        let mut row = 0_f32;
        for item in children {
            let min = item
                .style
                .min_width
                .unwrap_or(4.)
                .max(2. * item.style.inset.unwrap_or(0.) + 2.);
            let required = ((min + gap) / unit).ceil() as usize;
            let span = usize::from(item.style.span.unwrap_or(1))
                .max(required)
                .min(columns);
            if used + span > columns {
                top += row + gap;
                used = 0;
                row = 0.;
            }
            let space = (unit * span as f32 - gap).min(area.width);
            let width = child_width(item.style, space);
            let x = area.x + unit * used as f32 + offset(item.style, space - width, false);
            let rect = Rect {
                x,
                y: area.y + top,
                width,
                height: 0.,
            };
            row = row.max(self.place(*item, rect, depth + 1, Some(&parent.node.id))?);
            used += span;
        }
        Some((top + row, columns < count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_anchors_do_not_drift() {
        let mut style = Style {
            x_percent: Some(75),
            ..Default::default()
        };
        assert_eq!(style.pinned_axis(false, 40., 8.), 24.);
        style.pivot_x = Some(100);
        style.offset_x = Some(-0.5);
        style.shift_x = Some(10);
        assert_eq!(style.pinned_axis(false, 40., 8.), 25.5);
        for _ in 0..20 {
            style = serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
        }
        assert_eq!(style.pinned_axis(false, 40., 8.), 25.5);
    }

    #[test]
    fn peer_is_local_and_cannot_escape_the_padded_parent() {
        let bounds = Rect {
            x: 2.,
            y: 3.,
            width: 50.,
            height: 40.,
        };
        let peer = Rect {
            x: 9.,
            y: 10.,
            width: 30.,
            height: 20.,
        };
        let item = Rect {
            width: 8.,
            height: 6.,
            ..bounds
        };
        let style = Style {
            x_percent: Some(100),
            pivot_x: Some(100),
            offset_x: Some(-0.5),
            offset_y: Some(-30.),
            ..Default::default()
        };
        let result = pin(style, item, bounds, peer);
        assert_eq!((result.x, result.y), (30.5, 3.));
    }

    #[test]
    fn a_grid_loses_one_track_at_a_time() {
        assert_eq!(tracks(62., 1., 20., 3), 3);
        assert_eq!(tracks(61., 1., 20., 3), 2);
        assert_eq!(tracks(40., 1., 20., 3), 1);
        assert_eq!(tracks(12., 1., 20., 3), 1);
    }
}
