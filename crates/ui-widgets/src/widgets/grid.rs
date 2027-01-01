//! Logical coordinates are stable across resizes. Reserve pinned islands
//! before auto-flow. The bottom edge is open to avoid dropping collisions.
use super::*;

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}
impl Rect {
    fn intersects(self, r: Self) -> bool {
        self.x < r.x + r.w && self.x + self.w > r.x && self.y < r.y + r.h && self.y + self.h > r.y
    }
    #[cfg(test)]
    pub fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
pub(super) fn place(tiles: &[Tile], columns: usize) -> Vec<Rect> {
    let cols = columns.clamp(1, 6);
    let mut order: Vec<_> = (0..tiles.len()).collect();
    order.sort_by_key(|&i| (!tiles[i].layout.locked, tiles[i].layout.cell.is_none()));
    let mut rects = vec![Rect::default(); tiles.len()];
    for i in order {
        let t = &tiles[i];
        let w = usize::from(t.span).min(cols);
        let h = usize::from(t.layout.height);
        let start = t.layout.cell.map_or(0, |c| {
            usize::from(c / 6) * cols + usize::from(c % 6).min(cols - w)
        });
        for pos in start.. {
            let r = Rect {
                x: pos % cols,
                y: pos / cols,
                w,
                h,
            };
            if r.x + w <= cols && rects.iter().all(|q| q.w == 0 || !q.intersects(r)) {
                rects[i] = r;
                break;
            }
        }
    }
    rects
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reflows_even_twelve_stacked_islands() {
        for cols in 1..=6 {
            for seed in 0..36 {
                let tiles: Vec<_> = (0..LIMIT)
                    .map(|i| {
                        let mut tile = Tile::new(Source::Count);
                        tile.layout.height = 1 + (i % 3) as u8;
                        tile.span = 1 + ((i + 2) % 3) as u8;
                        tile.layout.cell = Some(seed);
                        tile.layout.locked = i == 2;
                        tile
                    })
                    .collect();
                let r = place(&tiles, cols);
                assert_eq!(r, place(&tiles, cols));
                assert_eq!(r[2].y, usize::from(seed / 6));
                for (i, t) in r.iter().enumerate() {
                    assert!(t.x + t.w <= cols && t.y < 6 + LIMIT * 3);
                    assert!(r[..i].iter().all(|q| !q.intersects(*t)));
                }
            }
        }
    }
    #[test]
    fn auto_fills_hole() {
        let mut t = Tile::new(Source::Clock);
        t.layout.cell = Some(1);
        let r = place(&[t, Tile::new(Source::Count)], 6);
        assert!(r[1].contains(0, 0));
    }
}
