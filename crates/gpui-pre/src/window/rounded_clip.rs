//! Keep radii in the same device-space coordinates as the sampled image and
//! the background. ContentMask still handles arbitrary rectangular clipping.
//! For aligned layers, use the existing per-corner SDF on every backend.
use super::{Bounds, Corners, Pixels, ScaledPixels, Window};
use crate::WindowSurface;

pub(super) struct RoundedClip {
    outer: WindowSurface,
    inner: Bounds<ScaledPixels>,
}

impl Window {
    pub(crate) fn record_window_surface(&mut self, bounds: Bounds<Pixels>, radii: Corners<Pixels>) {
        let bounds = self.snap_bounds(bounds);
        if !bounds.is_empty() {
            self.next_frame.scene.window_surface(WindowSurface {
                bounds,
                radii: radii
                    .scale(self.scale_factor())
                    .clamp_radii_for_quad_size(bounds.size),
            });
        }
    }

    pub(crate) fn with_rounded_clip(
        &mut self,
        bounds: Bounds<Pixels>,
        inner: Bounds<Pixels>,
        radii: Corners<Pixels>,
        paint: impl FnOnce(&mut Self),
    ) {
        self.rounded_clips.push(RoundedClip {
            outer: WindowSurface {
                bounds: self.snap_bounds(bounds),
                radii: radii.scale(self.scale_factor()),
            },
            inner: self.snap_bounds(inner),
        });
        paint(self);
        self.rounded_clips.pop();
    }

    pub(super) fn clipped_radii(
        &self,
        bounds: Bounds<ScaledPixels>,
        mut radii: Corners<ScaledPixels>,
    ) -> Corners<ScaledPixels> {
        if self.rounded_clips.is_empty() {
            return radii;
        }
        let limit = bounds.size.width.min(bounds.size.height) / 2.;
        for clip in self.rounded_clips.iter().rev() {
            let outer = clip.outer.bounds;
            let inner = clip.inner;
            // Match either the outer edge (absolute overlays) or the inside
            // edge of a border (normal flow). Never round an unrelated inset
            // child, the cut of a scrolling viewport, or the opposite edge.
            let left = bounds.left() == outer.left() || bounds.left() == inner.left();
            let right = bounds.right() == outer.right() || bounds.right() == inner.right();
            if !left && !right {
                continue;
            }
            let top = bounds.top() == outer.top() || bounds.top() == inner.top();
            let bottom = bounds.bottom() == outer.bottom() || bounds.bottom() == inner.bottom();
            let merge = |radius: &mut ScaledPixels,
                         parent: ScaledPixels,
                         dx: ScaledPixels,
                         dy: ScaledPixels| {
                let inherited = (parent - dx.min(dy)).min(limit);
                *radius = (*radius).max(inherited);
            };
            let r = clip.outer.radii;
            if left && top {
                merge(
                    &mut radii.top_left,
                    r.top_left,
                    bounds.left() - outer.left(),
                    bounds.top() - outer.top(),
                );
            }
            if right && top {
                merge(
                    &mut radii.top_right,
                    r.top_right,
                    outer.right() - bounds.right(),
                    bounds.top() - outer.top(),
                );
            }
            if right && bottom {
                merge(
                    &mut radii.bottom_right,
                    r.bottom_right,
                    outer.right() - bounds.right(),
                    outer.bottom() - bounds.bottom(),
                );
            }
            if left && bottom {
                merge(
                    &mut radii.bottom_left,
                    r.bottom_left,
                    bounds.left() - outer.left(),
                    outer.bottom() - bounds.bottom(),
                );
            }
        }
        radii
    }
}
