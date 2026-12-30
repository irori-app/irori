//! Transform paint primitives without changing hit testing or measurement.
use super::{PaintOperation, Primitive, Scene};
use crate::{Bounds, Point, ScaledPixels, point};

type Rect = Bounds<ScaledPixels>;

#[derive(Clone, Copy)]
pub(crate) struct Visual {
    origin: Point<ScaledPixels>,
    delta: Point<ScaledPixels>,
    zoom: f32,
    clip: Rect,
}

impl Scene {
    pub(crate) fn begin_visual(
        &mut self,
        origin: Point<ScaledPixels>,
        delta: Point<ScaledPixels>,
        zoom: f32,
        clip: Rect,
    ) {
        self.push_visual(Visual {
            origin,
            delta,
            zoom,
            clip,
        });
    }

    pub(super) fn push_visual(&mut self, v: Visual) {
        self.visuals.push(v);
        self.paint_operations.push(PaintOperation::BeginVisual(v));
    }

    pub(crate) fn pop_visual(&mut self) {
        self.visuals.pop();
        self.paint_operations.push(PaintOperation::EndVisual);
    }
}

impl Visual {
    fn position(self, p: Point<ScaledPixels>) -> Point<ScaledPixels> {
        let o = self.origin;
        point(
            o.x + (p.x - o.x) * self.zoom + self.delta.x,
            o.y + (p.y - o.y) * self.zoom + self.delta.y,
        )
    }

    pub(super) fn bounds(self, b: Rect) -> Rect {
        Bounds {
            origin: self.position(b.origin),
            size: b.size.map(|v| v * self.zoom),
        }
    }

    fn mask(self, b: Rect) -> Rect {
        if b == self.clip {
            self.clip
        } else {
            self.bounds(b).intersect(&self.clip)
        }
    }

    pub(super) fn project(self, primitive: &mut Primitive) {
        macro_rules! project {
            ($p:expr) => {{
                $p.bounds = self.bounds($p.bounds);
                $p.content_mask.bounds = self.mask($p.content_mask.bounds);
            }};
        }
        match primitive {
            Primitive::Quad(p) => {
                project!(p);
                p.corner_radii = p.corner_radii.map(|v| *v * self.zoom);
                p.border_widths = p.border_widths.map(|v| *v * self.zoom);
            }
            Primitive::Shadow(p) => {
                project!(p);
                p.element_bounds = self.bounds(p.element_bounds);
                p.corner_radii = p.corner_radii.map(|v| *v * self.zoom);
                p.element_corner_radii = p.element_corner_radii.map(|v| *v * self.zoom);
                p.blur_radius *= self.zoom;
            }
            Primitive::Path(p) => {
                project!(p);
                for vertex in &mut p.vertices {
                    vertex.xy_position = self.position(vertex.xy_position);
                    vertex.content_mask.bounds = self.mask(vertex.content_mask.bounds);
                }
            }
            Primitive::Underline(p) => {
                project!(p);
                p.thickness *= self.zoom;
            }
            Primitive::MonochromeSprite(p) => project!(p),
            Primitive::SubpixelSprite(p) => project!(p),
            Primitive::PolychromeSprite(p) => {
                project!(p);
                p.corner_radii = p.corner_radii.map(|v| *v * self.zoom);
            }
            Primitive::Surface(p) => project!(p),
        }
    }
}

/// A frame-local offer contains geometry only. The atlas tile always comes
/// from the current destination. A missing image removes the offer.
#[derive(Clone, Copy)]
pub(crate) struct Artwork {
    key: u64,
    detail: bool,
    destination: Rect,
    shown: Rect,
    travel: Option<Travel>,
}

#[derive(Clone, Copy)]
struct Travel {
    from: Rect,
    started: scheduler::Instant,
    duration_ms: f32,
}

impl Travel {
    fn sample(self, to: Rect, now: scheduler::Instant) -> (Rect, bool) {
        let t = (now.saturating_duration_since(self.started).as_secs_f32() * 1000.
            / self.duration_ms)
            .min(1.);
        if t >= 1. {
            return (to, false);
        }
        let progress = t * t * (3. - 2. * t);
        let mix = |a: ScaledPixels, b: ScaledPixels| a + (b - a) * progress;
        let from = self.from;
        let rect = Bounds::new(
            point(
                mix(from.origin.x, to.origin.x),
                mix(from.origin.y, to.origin.y),
            ),
            crate::size(
                mix(from.size.width, to.size.width),
                mix(from.size.height, to.size.height),
            ),
        );
        (rect, true)
    }
}

impl Scene {
    pub(crate) fn share_artwork(
        &mut self,
        previous: &Self,
        first: usize,
        key: u64,
        detail: bool,
        duration_ms: u16,
        now: scheduler::Instant,
    ) -> bool {
        // Do not animate placeholders, cross-fades with two images, or an
        // ambiguous selection. Record at most one hover and one selection.
        if self.polychrome_sprites.len() != first + 1
            || self.artwork.len() >= 2
            || self.artwork.iter().any(|a| a.key == key)
            || duration_ms == 0
        {
            return false;
        }
        let Some(sprite) = self.polychrome_sprites.get_mut(first) else {
            return false;
        };
        let dest = sprite.bounds;
        if dest.is_empty() || sprite.opacity < 0.01 {
            return false;
        }
        let Some(old) = previous.artwork.iter().find(|a| a.key == key) else {
            self.artwork.push(Artwork {
                key,
                detail,
                destination: dest,
                shown: dest,
                travel: None,
            });
            return false;
        };
        let mut travel = if old.detail != detail {
            // Interrupt at the last actually presented rect. A reversal
            // traverses the remaining fraction, with no delay or stale timer.
            let ms = f32::from(duration_ms.min(320));
            let fraction = old
                .travel
                .map(|t| {
                    (now.saturating_duration_since(t.started).as_secs_f32() * 1000. / t.duration_ms)
                        .clamp(0.05, 1.)
                })
                .unwrap_or(1.);
            Some(Travel {
                from: old.shown,
                started: now,
                duration_ms: ms * fraction,
            })
        } else if old.destination == dest {
            old.travel
        } else {
            None
        };
        let mut shown = dest;
        if let Some(t) = travel {
            let (rect, running) = t.sample(dest, now);
            if running {
                shown = rect;
                let factor = rect.size.width.0 / dest.size.width.0;
                sprite.bounds = rect;
                sprite.corner_radii = sprite.corner_radii.map(|v| *v * factor);
                sprite.content_mask.bounds = rect;
                sprite.order = u32::MAX - 1;
            } else {
                travel = None;
            }
        }
        self.artwork.push(Artwork {
            key,
            detail,
            destination: dest,
            shown,
            travel,
        });
        travel.is_some()
    }
}
