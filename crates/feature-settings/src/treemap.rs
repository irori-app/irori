//! Squarified treemap layout (Bruls, Huizing and van Wijk): rectangles whose
//! areas follow the values, kept as close to square as the values allow, so
//! the largest games read at a glance and small ones still get a tile.
//!
//! Pure geometry in fractions of the bounds, so the view lays tiles out with
//! relative lengths and the layout is unit-tested.

/// A rectangle in fractions of the treemap's width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Lay out `values` (largest first gives the best result) in a `width` by
/// `height` area, returning one rectangle per value in fractions of that area,
/// in the same order. Values of zero or less get an empty rectangle.
pub(crate) fn squarify(values: &[f64], width: f64, height: f64) -> Vec<Rect> {
    let zero = Rect {
        x: 0.,
        y: 0.,
        w: 0.,
        h: 0.,
    };
    let mut out = vec![zero; values.len()];
    let total: f64 = values.iter().filter(|v| **v > 0.).sum();
    if total <= 0. || width <= 0. || height <= 0. {
        return out;
    }
    let scale = width * height / total;
    let items: Vec<(usize, f64)> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0.)
        .map(|(ix, v)| (ix, v * scale))
        .collect();

    // The part still free, in the same units as the areas.
    let mut free = (0., 0., width, height);
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut rest = items.as_slice();
    while let Some((&next, tail)) = rest.split_first() {
        let side = free.2.min(free.3);
        let prev_worst = if row.is_empty() {
            f64::INFINITY
        } else {
            worst(&row, side)
        };
        row.push(next);
        if row.len() == 1 || worst(&row, side) <= prev_worst {
            rest = tail;
            continue;
        }
        row.pop();
        place(&row, &mut free, &mut out, width, height);
        row.clear();
    }
    if !row.is_empty() {
        place(&row, &mut free, &mut out, width, height);
    }
    out
}

/// The worst aspect ratio of `row` laid along a side of length `side`.
fn worst(row: &[(usize, f64)], side: f64) -> f64 {
    let sum: f64 = row.iter().map(|(_, a)| a).sum();
    let (min, max) = row.iter().fold((f64::INFINITY, 0f64), |(lo, hi), (_, a)| {
        (lo.min(*a), hi.max(*a))
    });
    let (side2, sum2) = (side * side, sum * sum);
    (side2 * max / sum2).max(sum2 / (side2 * min))
}

/// Lay `row` along the shorter side of `free`, advancing `free` past the strip.
fn place(
    row: &[(usize, f64)],
    free: &mut (f64, f64, f64, f64),
    out: &mut [Rect],
    width: f64,
    height: f64,
) {
    let (x, y, w, h) = *free;
    let sum: f64 = row.iter().map(|(_, a)| a).sum();
    let mut offset = 0.;
    if w >= h {
        let col = sum / h;
        for &(ix, area) in row {
            let len = area / col;
            out[ix] = Rect {
                x: (x / width) as f32,
                y: ((y + offset) / height) as f32,
                w: (col / width) as f32,
                h: (len / height) as f32,
            };
            offset += len;
        }
        *free = (x + col, y, (w - col).max(0.), h);
    } else {
        let band = sum / w;
        for &(ix, area) in row {
            let len = area / band;
            out[ix] = Rect {
                x: ((x + offset) / width) as f32,
                y: (y / height) as f32,
                w: (len / width) as f32,
                h: (band / height) as f32,
            };
            offset += len;
        }
        *free = (x, y + band, w, (h - band).max(0.));
    }
}

#[cfg(test)]
#[path = "treemap_tests.rs"]
mod tests;
