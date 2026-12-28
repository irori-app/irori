//! Where the covers of a shelf's strip sit when their widths differ: wide art
//! is drawn in its own shape, so one shelf mixes 16:9 and 920×430 covers.

use super::{FOCUS_SCALE, TILE_GAP};

/// Room a cover `width` wide takes on a strip, its focused size included.
fn slot(width: f32) -> f32 {
    width * FOCUS_SCALE + TILE_GAP
}

/// The furthest a strip of `len` covers scrolls: the first cover shown once
/// the last one is in view across `room`. `width` gives a cover's width.
pub fn strip_last_start(len: usize, room: f32, width: impl Fn(usize) -> f32) -> usize {
    let mut used = 0.0;
    let mut first = len.saturating_sub(1);
    for ix in (0..len).rev() {
        used += slot(width(ix));
        if used > room {
            break;
        }
        first = ix;
    }
    first
}

/// The covers built for a strip, from the one at index `first` on.
#[derive(Debug, Clone, PartialEq)]
pub struct StripTrack {
    first: usize,
    /// How far each built cover's left edge is from the first slot's.
    edges: Vec<f32>,
    /// Room taken by a cover that isn't built, at the usual width.
    usual: f32,
}

impl StripTrack {
    pub fn new(first: usize, widths: impl Iterator<Item = f32>, usual: f32) -> Self {
        let mut left = 0.0;
        let edges = widths
            .map(|width| {
                let edge = left + (slot(width) - width) / 2.0;
                left += slot(width);
                edge
            })
            .collect();
        Self {
            first,
            edges,
            usual: slot(usual),
        }
    }

    /// How far left of its start the strip is when the cover at `at` leads.
    /// Between two covers while it glides from one to the next.
    pub fn offset(&self, at: f32) -> f32 {
        let at = at - self.first as f32;
        let edge = |ix: usize| self.edges.get(ix).copied();
        let (Some(head), Some(tail)) = (edge(0), self.edges.last().copied()) else {
            return 0.0;
        };
        if at <= 0.0 {
            return head + at * self.usual;
        }
        let ix = at.floor() as usize;
        match (edge(ix), edge(ix + 1)) {
            (Some(from), Some(to)) => from + (to - from) * at.fract(),
            _ => tail + (at - (self.edges.len() - 1) as f32) * self.usual,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{strip_start, strip_tiles};
    use super::*;

    #[test]
    fn covers_of_one_width_scroll_as_a_plain_strip() {
        let (room, gutter, tile) = (106.0, 3.0, 18.5);
        for len in [0, 1, 3, 8, 40] {
            let shown = strip_tiles(room + gutter, gutter, tile);
            assert_eq!(
                strip_last_start(len, room, |_| tile),
                strip_start(usize::MAX, len, shown).min(len.saturating_sub(1))
            );
        }
        let track = StripTrack::new(2, [tile; 6].into_iter(), tile);
        for at in [0.0, 1.5, 2.0, 3.25, 7.0, 9.5] {
            let plain = (at - 2.0) * slot(tile) + (slot(tile) - tile) / 2.0;
            assert!((track.offset(at) - plain).abs() < 1e-3, "{at}");
        }
    }

    #[test]
    fn the_leading_cover_starts_at_the_gutter_whatever_its_width() {
        let widths = [18.5, 22.3, 18.5, 22.3];
        let track = StripTrack::new(0, widths.into_iter(), 18.5);
        let mut left = 0.0;
        for (ix, width) in widths.into_iter().enumerate() {
            let edge = left + (slot(width) - width) / 2.0;
            assert!((track.offset(ix as f32) - edge).abs() < 1e-3);
            left += slot(width);
        }
        // Gliding never jumps or turns back.
        let steps: Vec<f32> = (0..=60).map(|i| track.offset(i as f32 / 10.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] < 4.0));
    }

    #[test]
    fn the_end_of_a_strip_of_wide_covers_comes_into_view() {
        let room = 100.0;
        let last = strip_last_start(12, room, |_| 22.3);
        let used = |from: usize| (from..12).map(|_| slot(22.3)).sum::<f32>();
        assert!(used(last) <= room && used(last - 1) > room);
        // One cover wider than the strip still leads it.
        assert_eq!(strip_last_start(3, 10.0, |_| 22.3), 2);
    }
}
