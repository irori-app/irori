//! Normalized magnetic guides. Reject intersections in the scene validator.
use super::*;
pub(super) fn adjust(
    layout: &Layout,
    node: &str,
    kind: PointKind,
    [dx, dy]: [f32; 2],
    snap: bool,
) -> Option<[f32; 4]> {
    let [x, y, w, h] = *layout.areas.get(node)?;
    let axis = |start: f32, len: f32, d: f32, horizontal: bool| {
        let resize = kind == PointKind::Size;
        let (lo, hi) = if resize {
            ((start + 0.06).min(1.), 1.)
        } else {
            (0., (1. - len).max(0.))
        };
        let raw = (start + if resize { len } else { 0. } + d).clamp(lo, hi);
        let mut best = raw;
        let mut near = 0.012;
        let mut consider = |v: f32| {
            let dist = (raw - v).abs();
            if snap && dist < near && (lo..=hi).contains(&v) {
                best = v;
                near = dist;
            }
        };
        let mut align = |p: f32| {
            consider(p);
            if !resize {
                consider(p - len);
                consider(p - len * 0.5);
            }
        };
        for p in [0., 0.25, 0.5, 0.75, 1.] {
            align(p);
        }
        for (key, &[a, b, c, d]) in &layout.areas {
            if key == node {
                continue;
            }
            let (v, l) = if horizontal { (a, c) } else { (b, d) };
            for p in [v, v + l * 0.5, v + l] {
                align(p);
            }
        }
        if resize {
            (start, best - start)
        } else {
            (best, len)
        }
    };
    let (x, w) = axis(x, w, dx, true);
    let (y, h) = axis(y, h, dy, false);
    Some([x, y, w, h])
}
