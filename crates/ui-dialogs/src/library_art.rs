//! Bounded cover preparation for a virtual library viewport.
use crate::library_model::grid::Item;
use gpui_kit::{App, Entity, Resource, Task};
use irori_core::GameInfo;
use irori_services::art_cache::{
    encode::max_thumb_height,
    paths::{bucket, cover_required_width},
};
use irori_settings_schema::settings::CoverShape;
use irori_ui::art::{self, Art, LruImageCache, art_store, cached_aspect};
use irori_ui::components::cover_art_for;
use std::{
    cell::Cell,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
/// Debounce before warming disk thumbnails for rows just outside the viewport.
const OVERSCAN_PREFETCH_DELAY: Duration = Duration::from_millis(120);
/// Rows below and above the settled viewport to warm at `ArtPriority::Prefetch`.
const OVERSCAN_ROWS_BELOW: usize = 2;
const OVERSCAN_ROWS_ABOVE: usize = 1;
/// Hard cap on covers warmed per settled viewport so ultra-wide grids stay polite.
const OVERSCAN_MAX_COVERS: usize = 16;

#[derive(Default)]
struct Travel {
    last: Option<(f32, Instant)>,
    up: bool,
    fast: bool,
}

impl Travel {
    fn sample(&mut self, offset: f32, row: f32, now: Instant) {
        if let Some((previous, at)) = self.last {
            let delta = offset - previous;
            if delta == 0.0 {
                return;
            }
            let elapsed = now.saturating_duration_since(at);
            self.up = delta < 0.0;
            // A full row will enter before the settled prefetch could run.
            // Scrollbar jumps shouldn't predict across the skipped pages.
            self.fast = delta.abs() <= row
                && delta.abs() * OVERSCAN_PREFETCH_DELAY.as_secs_f32()
                    > row * elapsed.as_secs_f32();
        }
        self.last = Some((offset, now));
    }

    fn fast_at(&self, now: Instant) -> bool {
        self.fast
            && self
                .last
                .is_some_and(|(_, at)| now.saturating_duration_since(at) < OVERSCAN_PREFETCH_DELAY)
    }

    fn target(&self, visible: &Range<usize>, len: usize) -> Option<usize> {
        if self.up {
            visible.start.checked_sub(1)
        } else {
            overdraw(visible, len)
        }
    }
}

// A clamped range may end with a real partially visible row. Never omit it.
fn overdraw(range: &Range<usize>, len: usize) -> Option<usize> {
    (range.len() > 1 && range.end < len).then(|| range.end - 1)
}

fn decode_budget(used: usize, limit: usize, fast: bool) -> usize {
    // Keep space for the visible tiles, including decodes still in flight.
    (limit.saturating_sub(used) / 2).min(limit / if fast { 8 } else { 16 })
}

fn cost(width: u32, height: u32, aspect: Option<f32>) -> usize {
    let side = bucket(aspect.map_or(width, |a| cover_required_width(width, height, a)));
    (side as usize)
        .saturating_mul(max_thumb_height(side) as usize)
        .saturating_mul(4)
}

/// Physical dimensions and sources change on resize, zoom or layout switch.
#[derive(Clone, Copy, PartialEq)]
pub struct Artwork {
    pub shape: CoverShape,
    pub width: u32,
    pub height: u32,
    pub list_shape: CoverShape,
    pub list_width: u32,
    pub predict: bool,
}

#[derive(Default)]
pub struct OverscanPrefetch {
    travel: Travel,
    last: Option<(Range<usize>, Artwork, bool)>,
    settled: Option<Task<()>>,
    prepared: Rc<Cell<bool>>,
}

/// A cheap snapshot. Deferred work shares the virtual list's slices, never
/// copies the games, and is dropped as soon as the viewport changes.
#[derive(Clone)]
pub struct Viewport {
    pub items: Rc<Vec<Item>>,
    pub games: Arc<[Arc<GameInfo>]>,
    pub artwork: Artwork,
}

impl OverscanPrefetch {
    /// A stationary pointer can enter a tile just after the last wheel event.
    /// Expire on demand, even if there was no redraw while idle.
    pub fn scrolling_fast(&self) -> bool {
        self.travel.fast && self.travel.fast_at(Instant::now())
    }

    pub fn update(
        &mut self,
        view: Viewport,
        range: Range<usize>,
        offset: f32,
        row: f32,
        images: &Entity<LruImageCache>,
        cx: &mut App,
    ) -> Option<usize> {
        if range.is_empty() {
            return None;
        }
        if view.artwork.predict {
            self.travel.sample(offset, row, Instant::now());
        } else {
            self.travel = Travel::default();
        }
        let up = self.travel.up;
        let key = (range.clone(), view.artwork, up);
        let changed = self.last.as_ref() != Some(&key);
        let len = view.items.len();
        let extra = if view.artwork.predict {
            overdraw(&range, len)
        } else {
            None
        };
        if changed {
            self.prepared = Default::default();
        }
        if view.artwork.predict
            && !self.prepared.get()
            && let Some(ix) = self.travel.target(&range, len)
            && let Some(Item::GridRow { start, end }) = view.items.get(ix).copied()
        {
            // Enqueue after visible elements have requested their resources.
            // Replacing the token invalidates callbacks from older viewports.
            let token = Rc::downgrade(&self.prepared);
            let images = images.clone();
            let edge = view.clone();
            let fast = self.travel.fast;
            cx.defer(move |cx| {
                if let Some(done) = token.upgrade()
                    && !done.get()
                {
                    done.set(edge.warm_edge(start..end, fast, &images, cx));
                }
            });
        }
        if changed {
            self.last = Some(key);
            // Fast traversal already warms the leading edge. Do not follow
            // it with another batch of offscreen thumbnails at rest.
            self.settled = (!self.travel.fast).then(|| {
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(OVERSCAN_PREFETCH_DELAY)
                        .await;
                    cx.update(|cx| view.settled(range, up, cx));
                })
            });
        }
        extra
    }
}

impl Viewport {
    fn warm_edge(
        &self,
        range: Range<usize>,
        fast: bool,
        images: &Entity<LruImageCache>,
        cx: &mut App,
    ) -> bool {
        let Artwork {
            width: w,
            height: h,
            shape,
            ..
        } = self.artwork;
        let cache = images.read(cx);
        let mut budget = decode_budget(cache.total_bytes(), cache.max_bytes(), fast);
        let store = art_store(cx);
        let mut complete = true;
        for game in self
            .games
            .get(range)
            .unwrap_or_default()
            .iter()
            .take(OVERSCAN_MAX_COVERS)
        {
            if game.runner() == irori_core::Runner::Emulation {
                continue;
            }
            let Some(url) = cover_art_for(game, shape) else {
                continue;
            };
            let bytes = cost(w, h, cached_aspect(url, cx));
            if bytes > budget {
                continue;
            }
            budget -= bytes;
            // The viewport-scoped lookup can return an existing smaller
            // thumbnail during an upgrade. Never request a second size.
            match store.update(cx, |s, cx| s.get_cover(url, w, h, false, cx)) {
                Art::Ready(path) => {
                    images.update(cx, |images, cx| images.prefetch(Resource::Path(path), cx))
                }
                Art::Loading => complete = false,
                Art::Missing => {}
            }
        }
        complete
    }

    fn settled(&self, range: Range<usize>, up: bool, cx: &mut App) {
        let len = self.items.len();
        let below = range.end..range.end.saturating_add(OVERSCAN_ROWS_BELOW).min(len);
        let above = range.start.saturating_sub(OVERSCAN_ROWS_ABOVE)..range.start.min(len);
        let mut budget = OVERSCAN_MAX_COVERS;
        let a = self.artwork;
        let warm = |ix: usize| {
            if budget == 0 {
                return;
            }
            match self.items.get(ix).copied() {
                Some(Item::GridRow { start, end }) => {
                    for game in self.games.get(start..end).unwrap_or_default() {
                        if budget == 0 {
                            break;
                        }
                        if let Some(url) = cover_art_for(game, a.shape) {
                            art::prefetch_cover(url, a.width, a.height, false, cx);
                            budget -= 1;
                        }
                    }
                }
                Some(Item::ListRow(i) | Item::FocusListRow(i)) => {
                    if let Some(url) = self
                        .games
                        .get(i)
                        .and_then(|g| cover_art_for(g, a.list_shape))
                    {
                        art::prefetch_thumb(url, a.list_width, false, cx);
                        budget -= 1;
                    }
                }
                _ => {}
            }
        };
        if up {
            above.rev().chain(below).for_each(warm);
        } else {
            below.chain(above.rev()).for_each(warm);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_an_unclamped_extra_row_can_be_replaced() {
        assert_eq!(overdraw(&(0..1), 500), None);
        assert_eq!(overdraw(&(0..0), 0), None);
        assert_eq!(overdraw(&(7..10), 10), None);
        assert_eq!(overdraw(&(7..10), 11), Some(9));
    }

    #[test]
    fn fast_scroll_reversal_and_unchanged_redraw() {
        let mut travel = Travel::default();
        let t = Instant::now();
        travel.sample(0., 400., t);
        travel.sample(100., 400., t + Duration::from_millis(16));
        assert!(travel.fast);
        assert_eq!(travel.target(&(2..6), 100), Some(5));
        travel.sample(80., 400., t + Duration::from_millis(32));
        travel.sample(80., 400., t + Duration::from_millis(33));
        assert!(!travel.fast);
        assert_eq!(travel.target(&(2..6), 100), Some(1));
        assert_eq!(travel.target(&(0..3), 100), None);
        travel.sample(9000., 400., t + Duration::from_millis(50));
        assert!(!travel.fast);
        assert_eq!(travel.target(&(22..26), 100), Some(25));
    }

    #[test]
    fn stationary_redraw_does_not_extend_fast_hover() {
        let mut t = Travel::default();
        let start = Instant::now();
        let wheel = start + Duration::from_millis(16);
        t.sample(0., 400., start);
        assert!(!t.fast_at(start));
        t.sample(100., 400., wheel);
        t.sample(100., 400., wheel + Duration::from_millis(50));
        assert!(t.fast_at(wheel + Duration::from_millis(80)));
        assert!(!t.fast_at(wheel + OVERSCAN_PREFETCH_DELAY));
        t.sample(101., 400., wheel + Duration::from_secs(1));
        assert!(!t.fast_at(wheel + Duration::from_secs(1)));
    }

    #[test]
    fn high_dpi_and_memory_pressure_bound_advance_decoding() {
        let limit = 48 * 1024 * 1024;
        assert_eq!(decode_budget(limit + 1, limit, true), 0);
        assert_eq!(decode_budget(limit - 1024, limit, false), 512);
        assert!(decode_budget(0, limit, true) > decode_budget(0, limit, false));
        assert!(cost(200, 300, Some(1.5)) * 4 <= decode_budget(0, limit, false));
        assert!(cost(800, 1200, Some(0.5)) > decode_budget(0, limit, true));
    }
}
