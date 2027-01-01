//! Bounded packing by native block ID. The renderer uses the same line
//! assignments and lets intrinsic content increase track heights.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub row: u16,
    pub column: u16,
    pub rows: u16,
    pub span: u16,
    pub columns: u16,
    pub inset_x: f32,
}

impl Style {
    pub fn has_cell(self) -> bool {
        self.grid_row.is_some() || self.grid_column.is_some() || self.row_span.is_some()
    }
}

fn allocate(used: &mut Vec<u8>, style: Style, count: usize, span: usize) -> Cell {
    let rows = usize::from(style.row_span.unwrap_or(1)).clamp(1, 6);
    let start = usize::from(style.grid_row.unwrap_or(1).saturating_sub(1)).min(63);
    let col = usize::from(style.grid_column.unwrap_or(1).saturating_sub(1)).min(count - span);
    // A conflict can arise when the window narrows. Keep the column if
    // requested and advance to the next clear row. No control is covered.
    let mut row = start;
    loop {
        used.resize(used.len().max(row + rows), 0);
        let last = if style.grid_column.is_some() {
            col
        } else {
            count - span
        };
        for x in col..=last {
            let mask = (((1_u16 << span) - 1) << x) as u8;
            if let Some(slice) = used.get_mut(row..row + rows)
                && slice.iter().all(|bits| bits & mask == 0)
            {
                for bits in slice {
                    *bits |= mask;
                }
                return Cell {
                    row: row as u16 + 1,
                    column: x as u16 + 1,
                    rows: rows as u16,
                    span: span as u16,
                    columns: count as u16,
                    inset_x: 0.,
                };
            }
        }
        row += 1;
    }
}

impl<'a, F: Fn(Kind, f32) -> f32> Solver<'a, '_, F> {
    pub(super) fn pin_foreground(&mut self, start: usize, depth: u8, bounds: Rect) {
        let items = &mut self.plan.nodes[start..];
        let Some(idx) = items
            .iter()
            .position(|n| n.depth == depth + 1 && !n.kind.decoration())
        else {
            return;
        };
        let Some(item) = items.get(idx) else { return };
        let s = item.style;
        if s.x_percent.is_none()
            && s.y_percent.is_none()
            && s.pivot_x.is_none()
            && s.pivot_y.is_none()
            && s.offset_x.is_none()
            && s.offset_y.is_none()
            && s.shift_x.is_none()
            && s.shift_y.is_none()
        {
            return;
        }
        let r = responsive::pin(s, item.rect, bounds, bounds);
        let (dx, dy) = (r.x - item.rect.x, r.y - item.rect.y);
        for node in items.iter_mut().skip(idx) {
            node.rect.x += dx;
            node.rect.y += dy;
        }
    }

    pub(super) fn matrix(
        &mut self,
        children: &[Chosen<'a>],
        parent: Chosen<'a>,
        area: Rect,
        depth: u8,
        count: usize,
    ) -> Option<(f32, bool)> {
        let gap = parent.style.gap.unwrap_or(0.75);
        let mut cols = responsive::tracks(
            area.width,
            gap,
            parent.style.cell_min.unwrap_or(4.),
            count.clamp(1, 6),
        );
        if parent
            .style
            .stack_below_rem
            .is_some_and(|v| area.width < f32::from(v))
        {
            cols = 1
        }
        let unit = (area.width + gap) / cols as f32;
        let mut used = Vec::new();
        let mut cells = Vec::with_capacity(children.len());
        for pinned in [true, false] {
            for item in children {
                let s = item.style;
                if (s.grid_row.is_some() || s.grid_column.is_some()) != pinned {
                    continue;
                }
                let min = s
                    .min_width
                    .unwrap_or(4.)
                    .max(2. * s.inset.unwrap_or(0.) + 2.);
                let span = usize::from(s.span.unwrap_or(1))
                    .max(((min + gap) / unit).ceil() as usize)
                    .clamp(1, cols);
                cells.push((allocate(&mut used, s, cols, span), *item));
            }
        }
        cells.sort_by_key(|(cell, _)| (cell.row, cell.column));
        let mut heights = vec![0_f32; used.len()];
        let mut ranges = Vec::with_capacity(children.len());
        for (mut cell, item) in cells {
            let space = (unit * f32::from(cell.span) - gap).min(area.width);
            let width = child_width(item.style, space);
            cell.inset_x = offset(item.style, space - width, false);
            let x = area.x + unit * f32::from(cell.column - 1) + cell.inset_x;
            let first = self.plan.nodes.len();
            let h = self.place(
                item,
                Rect { x, width, ..area },
                depth + 1,
                Some(&parent.node.id),
            )?;
            let last = self.plan.nodes.len();
            if last == first {
                continue;
            }
            self.plan.nodes.get_mut(first)?.cell = Some(cell);
            ranges.push((cell, first..last, h));
        }
        // Resolve one-row items first, then distribute only unmet height.
        for span in 1..=6 {
            for (cell, _, h) in &ranges {
                if cell.rows != span {
                    continue;
                }
                let i = usize::from(cell.row - 1);
                let tracks = heights.get_mut(i..i + usize::from(span))?;
                let have = tracks.iter().sum::<f32>() + gap * f32::from(span - 1);
                let extra = (h - have).max(0.) / f32::from(span);
                for height in tracks {
                    *height += extra;
                }
            }
        }
        let mut top = 0.;
        for v in &mut heights {
            let height = *v;
            *v = top;
            top += height + gap;
        }
        for (cell, range, _) in ranges {
            let y = *heights.get(usize::from(cell.row - 1))?;
            for node in self.plan.nodes.get_mut(range)? {
                node.rect.y += y;
            }
        }
        Some(((top - gap).max(0.), cols < count))
    }
}
