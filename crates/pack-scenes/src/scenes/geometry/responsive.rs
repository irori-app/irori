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
#[path = "responsive_tests.rs"]
mod tests;
