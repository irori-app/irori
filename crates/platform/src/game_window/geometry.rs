//! Screen-space rectangles. Compare windows and outputs in the same coordinate
//! space (X11 root pixels or Wayland compositor logical pixels).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowRect {
    fn overlap(self, other: Self) -> u64 {
        fn shared(a: i32, len: u32, b: i32, other_len: u32) -> u64 {
            let end = (i64::from(a) + i64::from(len)).min(i64::from(b) + i64::from(other_len));
            (end - i64::from(a.max(b))).max(0) as u64
        }
        shared(self.x, self.width, other.x, other.width)
            * shared(self.y, self.height, other.y, other.height)
    }

    /// Pick only an unambiguous largest intersection. An equal split or
    /// detached output leaves the choice to the surface, then the primary.
    pub fn output(self, outputs: &[Self]) -> Option<usize> {
        let mut best = 0;
        let mut index = None;
        for (i, output) in outputs.iter().enumerate() {
            let overlap = self.overlap(*output);
            if overlap > best {
                index = Some(i);
                best = overlap;
            } else if overlap == best {
                index = None;
            }
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_overlap_without_assuming_positive_origins_or_retaining_removed_outputs() {
        let main = WindowRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left = WindowRect {
            x: -1280,
            y: -200,
            width: 1280,
            height: 800,
        };
        let outputs = [main, left];
        let game = WindowRect {
            x: -300,
            y: 10,
            width: 500,
            height: 200,
        };
        assert_eq!(game.output(&outputs), Some(1));
        assert_eq!(WindowRect { x: -250, ..game }.output(&outputs), None);
        assert_eq!(WindowRect { x: 100, ..game }.output(&outputs), Some(0));
        assert_eq!(left.output(&[main]), None);
        assert_eq!(main.output(&[main, main]), None);
        assert_eq!(main.output(&[]), None);
        assert_eq!(WindowRect { height: 0, ..game }.output(&outputs), None);
    }
}
