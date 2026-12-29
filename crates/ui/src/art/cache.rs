//! Bounded LRU image cache with item-count, decoded-BGRA byte budgets, and
//! event-driven decode completion eviction.
//!
//! GPUI decodes images into uncompressed BGRA `RenderImage` frames (`4 * w * h`
//! bytes per frame) and keeps them alive in CPU memory alongside GPU atlas
//! uploads. Tracking decoded bytes as each async decode completes lets the
//! cache immediately drop superseded width buckets (e.g. a 240 px thumbnail
//! replaced by 320 px after a Wayland scale change) and off-frame LRU entries
//! without waiting for a future paint pass, while protecting the active frame's
//! visible working set from eviction thrashing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{
    App, AppContext as _, Asset as _, Entity, EntityId, ImageCache, ImageCacheError,
    ImgResourceLoader, RenderImage, Resource, Task, WeakEntity, Window, hash,
};
use parking_lot::RwLock;

/// Minimum spacing between view repaint notifications during a burst of
/// concurrent image decodes (~1 frame at 60 Hz); idle completion flushes at once.
const DECODE_NOTIFY_BATCH_WINDOW: Duration = Duration::from_millis(16);

/// Default decoded-BGRA budget for general-purpose image caches (16 MiB).
pub const DEFAULT_IMAGE_BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// Decoded-BGRA budget for the Library Grid / Focus view (48 MiB, matching Big
/// Picture's budget so wide/2x covers do not evict neighbors while scrolling).
pub const GRID_IMAGE_BUDGET_BYTES: usize = 48 * 1024 * 1024;
/// Decoded-BGRA budget for Big Picture shelves and grid (48 MiB, holding two
/// full shelves of 720 px wide 2x covers plus overscan without eviction churn).
pub const BIG_PICTURE_IMAGE_BUDGET_BYTES: usize = 48 * 1024 * 1024;
/// Decoded-BGRA budget for Stores, Deals, News, Recomps, Mods, and Downloads (12 MiB).
pub const STORES_IMAGE_BUDGET_BYTES: usize = 12 * 1024 * 1024;
/// Decoded-BGRA budget for Game Page hero, screenshots, fullscreen viewer, and achievements (24 MiB).
pub const GAME_PAGE_IMAGE_BUDGET_BYTES: usize = 24 * 1024 * 1024;

type BurstDrainHook = fn(&mut App);

pub(crate) struct BurstTracker {
    in_flight: AtomicUsize,
    hook: RwLock<Option<BurstDrainHook>>,
}

impl BurstTracker {
    pub(crate) const fn new() -> Self {
        Self {
            in_flight: AtomicUsize::new(0),
            hook: RwLock::new(None),
        }
    }

    pub(crate) fn set_hook(&self, hook: BurstDrainHook) {
        *self.hook.write() = Some(hook);
    }

    pub(crate) fn enter(&'static self) -> BurstGuard {
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        BurstGuard {
            tracker: self,
            active: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::Acquire)
    }
}

static ART_BURST: BurstTracker = BurstTracker::new();

/// Register a zero-timer callback invoked on the `1 -> 0` burst-drain edge once
/// every active art thumbnail/ambient production job and `LruImageCache` decode
/// finishes.
pub fn set_burst_drain_hook(hook: fn(&mut App)) {
    ART_BURST.set_hook(hook);
}

/// RAII tracker for an active art thumbnail/ambient job or image decode.
///
/// Calling [`Self::finish`] on normal completion invokes the registered
/// burst-drain hook on the `1 -> 0` edge. Dropping without calling `finish`
/// (e.g. cancelled task) still decrements the counter cleanly without leaking.
pub(crate) struct BurstGuard {
    tracker: &'static BurstTracker,
    active: bool,
}

impl BurstGuard {
    pub(crate) fn enter() -> Self {
        ART_BURST.enter()
    }

    pub(crate) fn finish(mut self, cx: &mut App) {
        if !self.active {
            return;
        }
        self.active = false;
        let prev = self.tracker.in_flight.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            let hook = *self.tracker.hook.read();
            if let Some(hook) = hook {
                hook(cx);
            } else {
                irori_core::util::release_freed_memory();
            }
        }
    }
}

impl Drop for BurstGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            self.tracker.in_flight.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

enum CacheSlot {
    Loading(Vec<EntityId>),
    Ready(Result<Arc<RenderImage>, ImageCacheError>),
}

impl CacheSlot {
    fn ready_image(&self) -> Option<Arc<RenderImage>> {
        match self {
            Self::Ready(Ok(image)) => Some(Arc::clone(image)),
            _ => None,
        }
    }
}

struct CacheEntry {
    slot: CacheSlot,
    /// Kept beside `slot` so completing the task never drops its own `Task`
    /// handle from inside `poll()`. Dropping `CacheEntry` on eviction or
    /// `clear()` cancels any still-running background decode.
    _task: Task<()>,
    bytes: usize,
    epoch: u64,
    last_frame: u64,
    asset_group: Option<u64>,
    /// Intrusive doubly-linked LRU pointers (oldest at `lru_head`, newest at `lru_tail`).
    prev: Option<u64>,
    next: Option<u64>,
}

fn decoded_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count()).fold(0usize, |acc, ix| {
        acc.saturating_add(image.as_bytes(ix).map_or(0, <[u8]>::len))
    })
}

/// Identify thumbnails of the same art asset across `ArtStore` width buckets
/// (`<dir>/<hex-digest>-<bucket>.<ext>`) so decoding a newer width bucket
/// immediately evicts a stale older width from a previous frame.
pub(super) fn thumb_asset_group(resource: &Resource) -> Option<u64> {
    let Resource::Path(path) = resource else {
        return None;
    };
    let ext = path.extension()?.to_str()?;
    let stem = path.file_stem()?.to_str()?;
    let (prefix, width_str) = stem.rsplit_once('-')?;
    let width: u32 = width_str.parse().ok()?;
    if !super::BUCKETS.contains(&width)
        || prefix.len() < 12
        || !prefix.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(hash(&(path.parent(), prefix, ext)))
}

/// Image cache that keeps at most `capacity` decoded images and enforces a
/// `max_bytes` decoded BGRA budget immediately as async decodes complete.
/// Attach with `div().image_cache(cache.clone())`.
pub struct LruImageCache {
    self_handle: WeakEntity<Self>,
    items: HashMap<u64, CacheEntry>,
    lru_head: Option<u64>,
    lru_tail: Option<u64>,
    loading_count: usize,
    capacity: usize,
    max_bytes: usize,
    total_bytes: usize,
    generation: u64,
    frame_id: u64,
    in_paint_pass: bool,
    pending_notify: HashSet<EntityId>,
    notify_scheduled: bool,
    last_notify: Option<Instant>,
}

impl LruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        Self::with_budget(capacity, DEFAULT_IMAGE_BUDGET_BYTES, cx)
    }

    pub fn with_budget(capacity: usize, max_bytes: usize, cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|cx| Self {
            self_handle: cx.weak_entity(),
            items: HashMap::new(),
            lru_head: None,
            lru_tail: None,
            loading_count: 0,
            capacity: capacity.max(2),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            generation: 0,
            frame_id: 0,
            in_paint_pass: false,
            pending_notify: HashSet::new(),
            notify_scheduled: false,
            last_notify: None,
        });
        cx.observe_release(&entity, |cache, cx| cache.clear(None, cx))
            .detach();
        entity
    }

    /// Number of entries currently tracked (loading or decoded).
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the cache currently holds no entries.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total decoded BGRA bytes currently accounted for across cached entries.
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Configured decoded-BGRA byte budget.
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Monotonic generation incremented on every [`Self::clear`].
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[cfg(test)]
    pub(crate) fn is_ready(&self, resource: &Resource) -> bool {
        let key = hash(resource);
        self.items
            .get(&key)
            .is_some_and(|e| e.slot.ready_image().is_some())
    }

    /// Keep at most `capacity` decoded images from now on, dropping the least
    /// recently used ones that no longer fit. Pass `Some(window)` when called
    /// inside a window update so evicted textures leave the current window's
    /// sprite atlas too.
    pub fn set_capacity(&mut self, capacity: usize, window: Option<&mut Window>, cx: &mut App) {
        self.capacity = capacity.max(2);
        self.evict_excess(None, window, cx);
    }

    /// Reduce a hidden surface to one already-decoded focused asset within
    /// a byte limit. Do not start any reads or lower the next frame's budget.
    /// Forget all pending decodes, including ones for the same resource.
    pub fn trim_hidden(&mut self, urls: &[&str], limit: usize, window: &mut Window, cx: &mut App) {
        if window.visibility() != gpui_kit::WindowVisibility::Hidden {
            return;
        }
        let keys = super::try_art_store(cx)
            .map(|store| store.read(cx).retained_keys(urls))
            .unwrap_or_default();
        self.trim_to_ready(&keys, limit, window, cx);
    }

    fn trim_to_ready(
        &mut self,
        keys: &HashSet<u64>,
        limit: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.generation = self.generation.wrapping_add(1);
        self.pending_notify.clear();
        let mut cursor = self.lru_tail;
        let mut kept = false;
        while let Some(key) = cursor {
            let Some(entry) = self.items.get_mut(&key) else {
                break;
            };
            cursor = entry.prev;
            if !kept && keys.contains(&key) && entry.bytes > 0 && entry.bytes <= limit {
                kept = true;
                entry.epoch = self.generation;
            } else {
                self.evict_key(key, Some(window), cx);
            }
        }
    }

    /// Drop every cached image from memory and GPU sprite atlases, advancing
    /// the generation so any pre-clear decode is discarded.
    pub fn clear(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.lru_head = None;
        self.lru_tail = None;
        self.loading_count = 0;
        self.pending_notify.clear();
        self.total_bytes = 0;
        for (_, entry) in self.items.drain() {
            if let Some(image) = entry.slot.ready_image() {
                cx.drop_image(image, window.as_deref_mut());
            }
        }
        self.items.shrink_to_fit();
        self.pending_notify.shrink_to_fit();
    }

    /// Start decoding `resource` on the background pool if not already cached
    /// or loading, so the decoded frame is ready by the first paint pass.
    pub fn prefetch(&mut self, resource: Resource, cx: &mut App) {
        let key = hash(&resource);
        let generation = self.generation;
        if self
            .items
            .get(&key)
            .is_some_and(|entry| entry.epoch == generation)
        {
            return;
        }
        if self.items.contains_key(&key) {
            self.evict_key(key, None, cx);
        }
        self.start_decode(key, &resource, self.frame_id, None, cx);
    }

    fn link_back(&mut self, key: u64) {
        let old_tail = self.lru_tail;
        if let Some(tail) = old_tail
            && let Some(tail_entry) = self.items.get_mut(&tail)
        {
            tail_entry.next = Some(key);
        } else {
            self.lru_head = Some(key);
        }
        if let Some(entry) = self.items.get_mut(&key) {
            entry.prev = old_tail;
            entry.next = None;
        }
        self.lru_tail = Some(key);
    }

    fn unlink_neighbors(&mut self, prev: Option<u64>, next: Option<u64>) {
        match prev {
            Some(p) => {
                if let Some(entry) = self.items.get_mut(&p) {
                    entry.next = next;
                }
            }
            None => self.lru_head = next,
        }
        match next {
            Some(n) => {
                if let Some(entry) = self.items.get_mut(&n) {
                    entry.prev = prev;
                }
            }
            None => self.lru_tail = prev,
        }
    }

    fn start_decode(
        &mut self,
        key: u64,
        resource: &Resource,
        last_frame: u64,
        source: Option<gpui_kit::WindowId>,
        cx: &mut App,
    ) {
        irori_core::activity_metrics::count(|c| &c.decodes);
        let generation = self.generation;
        irori_core::activity_metrics::window_event(
            source,
            generation,
            if source.is_some() {
                "decode_visible"
            } else {
                "decode_prefetch"
            },
        );
        let future = ImgResourceLoader::load(resource.clone(), cx);
        let bg_task = cx.background_executor().spawn(future);
        let weak = self.self_handle.clone();
        let guard = BurstGuard::enter();
        let task = cx.spawn(async move |cx| {
            let result = bg_task.await;
            irori_core::activity_metrics::window_event(source, generation, "decode_finished");
            cx.update(|cx| {
                if let Some(entity) = weak.upgrade() {
                    let waiters = entity.update(cx, |cache, cx| {
                        cache.on_decode_complete(key, generation, result, cx)
                    });
                    for view_id in waiters {
                        cx.notify(view_id);
                    }
                } else if let Ok(image) = result {
                    cx.drop_image(image, None);
                }
                guard.finish(cx);
            });
        });

        self.loading_count += 1;
        self.items.insert(
            key,
            CacheEntry {
                slot: CacheSlot::Loading(Vec::new()),
                _task: task,
                bytes: 0,
                epoch: generation,
                last_frame,
                asset_group: thumb_asset_group(resource),
                prev: None,
                next: None,
            },
        );
        self.link_back(key);
    }

    fn evict_key(&mut self, key: u64, window: Option<&mut Window>, cx: &mut App) {
        if let Some(entry) = self.items.remove(&key) {
            self.unlink_neighbors(entry.prev, entry.next);
            if matches!(entry.slot, CacheSlot::Loading(_)) {
                self.loading_count = self.loading_count.saturating_sub(1);
            }
            self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
            if let Some(image) = entry.slot.ready_image() {
                cx.drop_image(image, window);
            }
        }
    }

    fn evict_superseded(&mut self, keep_key: u64, group: u64, cx: &mut App) {
        let mut cursor = self.lru_head;
        while let Some(key) = cursor {
            let Some((next, matches_stale)) = self.items.get(&key).map(|entry| {
                (
                    entry.next,
                    key != keep_key
                        && entry.last_frame < self.frame_id
                        && entry.asset_group == Some(group),
                )
            }) else {
                break;
            };
            cursor = next;
            if matches_stale {
                self.evict_key(key, None, cx);
            }
        }
    }

    /// Cancel still-decoding (`CacheSlot::Loading`) entries from prior frames
    /// that scrolled off-screen so GPUI's background decode pool immediately
    /// focuses on currently visible tiles while already-decoded `Ready` entries
    /// stay warm in the LRU up to budget.
    fn cancel_off_frame_loading(&mut self, cx: &mut App) {
        if self.loading_count == 0 {
            return;
        }
        let mut cursor = self.lru_head;
        while let Some(key) = cursor {
            let Some((next, stale_loading)) = self.items.get(&key).map(|entry| {
                (
                    entry.next,
                    entry.last_frame < self.frame_id && matches!(entry.slot, CacheSlot::Loading(_)),
                )
            }) else {
                break;
            };
            cursor = next;
            if stale_loading {
                self.evict_key(key, None, cx);
                if self.loading_count == 0 {
                    break;
                }
            }
        }
    }

    fn evict_excess(
        &mut self,
        protected: Option<u64>,
        mut window: Option<&mut Window>,
        cx: &mut App,
    ) {
        // Enforce item capacity and decoded-BGRA budget strictly against
        // off-frame / stale LRU entries in a single O(k) forward pass from the
        // LRU head so active frames never cancel active decodes or thrash.
        let mut cursor = self.lru_head;
        while let Some(key) = cursor {
            let over_cap = self.items.len() > self.capacity;
            let over_bytes = self.total_bytes > self.max_bytes && self.items.len() > 1;
            if !over_cap && !over_bytes {
                break;
            }
            let Some((next, off_frame)) = self
                .items
                .get(&key)
                .map(|entry| (entry.next, entry.last_frame < self.frame_id))
            else {
                break;
            };
            cursor = next;
            if Some(key) != protected && off_frame {
                self.evict_key(key, window.as_deref_mut(), cx);
            }
        }
    }

    fn touch(&mut self, key: u64) {
        if self.lru_tail == Some(key) {
            return;
        }
        let Some((prev, next)) = self.items.get(&key).map(|entry| (entry.prev, entry.next)) else {
            return;
        };
        self.unlink_neighbors(prev, next);
        self.link_back(key);
    }

    fn on_decode_complete(
        &mut self,
        key: u64,
        epoch: u64,
        result: Result<Arc<RenderImage>, ImageCacheError>,
        cx: &mut App,
    ) -> Vec<EntityId> {
        if self.generation != epoch || !self.items.contains_key(&key) {
            if let Ok(image) = result {
                cx.drop_image(image, None);
            }
            return Vec::new();
        }
        let bytes = result.as_ref().map_or(0, |img| decoded_bytes(img));
        let mut waiters = Vec::new();
        let mut group = None;
        if let Some(entry) = self.items.get_mut(&key) {
            if entry.epoch != epoch {
                if let Ok(image) = result {
                    cx.drop_image(image, None);
                }
                return Vec::new();
            }
            let prev_slot = std::mem::replace(&mut entry.slot, CacheSlot::Ready(result));
            if let CacheSlot::Loading(w) = prev_slot {
                self.loading_count = self.loading_count.saturating_sub(1);
                waiters = w;
            }
            self.total_bytes = self
                .total_bytes
                .saturating_sub(entry.bytes)
                .saturating_add(bytes);
            irori_core::activity_metrics::decoded(bytes);
            entry.bytes = bytes;
            if bytes > 0 {
                group = entry.asset_group;
            }
        }
        if let Some(group) = group {
            self.evict_superseded(key, group, cx);
        }
        self.evict_excess(Some(key), None, cx);
        self.queue_waiter_notifications(waiters, cx)
    }

    /// Coalesce burst decode completions into at most one repaint notification
    /// per unique view every [`DECODE_NOTIFY_BATCH_WINDOW`] (`16 ms`), flushing
    /// immediately when the decode burst drains so the final image never waits.
    fn queue_waiter_notifications(
        &mut self,
        waiters: Vec<EntityId>,
        cx: &mut App,
    ) -> Vec<EntityId> {
        if waiters.is_empty() {
            return Vec::new();
        }
        self.pending_notify.extend(waiters);
        let any_loading = self.loading_count > 0;
        let now = Instant::now();
        let due_now = !any_loading
            || self
                .last_notify
                .is_none_or(|last| now.duration_since(last) >= DECODE_NOTIFY_BATCH_WINDOW);
        if due_now {
            self.last_notify = Some(now);
            let out = self.pending_notify.drain().collect();
            shrink_if_empty!(self.pending_notify);
            return out;
        }
        if !self.notify_scheduled {
            self.notify_scheduled = true;
            let delay = self
                .last_notify
                .map(|last| DECODE_NOTIFY_BATCH_WINDOW.saturating_sub(now.duration_since(last)))
                .unwrap_or(DECODE_NOTIFY_BATCH_WINDOW);
            let weak = self.self_handle.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(delay).await;
                cx.update(|cx| {
                    if let Some(entity) = weak.upgrade() {
                        let flush = entity.update(cx, |cache, _| {
                            cache.notify_scheduled = false;
                            if cache.pending_notify.is_empty() {
                                Vec::new()
                            } else {
                                cache.last_notify = Some(Instant::now());
                                cache.pending_notify.drain().collect()
                            }
                        });
                        for view_id in flush {
                            cx.notify(view_id);
                        }
                    }
                });
            })
            .detach();
        }
        Vec::new()
    }
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        if !self.in_paint_pass {
            self.frame_id = self.frame_id.wrapping_add(1);
            self.in_paint_pass = true;
            let weak = self.self_handle.clone();
            // Evict off-frame entries only after the full draw pass finishes so
            // earlier cache misses in the frame (e.g. a newly scrolled-in top
            // row) never evict still-visible siblings whose `last_frame` has
            // not been stamped for `current_frame` yet.
            cx.defer(move |cx| {
                weak.update(cx, |cache, cx| {
                    cache.in_paint_pass = false;
                    cache.cancel_off_frame_loading(cx);
                    cache.evict_excess(None, None, cx);
                })
                .ok();
            });
        }
        let current_frame = self.frame_id;
        let key = hash(resource);
        let generation = self.generation;

        if self
            .items
            .get(&key)
            .is_some_and(|entry| entry.epoch != generation)
        {
            self.evict_key(key, Some(window), cx);
        }

        if !self.items.contains_key(&key) {
            if window.visibility() == gpui_kit::WindowVisibility::Hidden
                || super::priority::wait_for_command(window, cx)
            {
                return None;
            }
            self.start_decode(
                key,
                resource,
                current_frame,
                Some(window.window_handle().window_id()),
                cx,
            );
        }

        self.touch(key);
        let view_id = window.current_view();
        let entry = self.items.get_mut(&key)?;
        entry.last_frame = current_frame;
        match &mut entry.slot {
            CacheSlot::Ready(result) => Some(result.clone()),
            CacheSlot::Loading(waiters) => {
                if !waiters.contains(&view_id) {
                    waiters.push(view_id);
                }
                None
            }
        }
    }
}
