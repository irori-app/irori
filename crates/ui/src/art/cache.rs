//! Bounded LRU image cache with both item-count and decoded-BGRA byte budgets.
//!
//! GPUI decodes images into uncompressed BGRA `RenderImage` frames (`4 * w * h`
//! bytes per frame) and keeps them alive in CPU memory alongside GPU atlas
//! uploads. Bounding only by item count lets 24 to 48 wide banners spike
//! decoded memory past 40 MiB; tracking exact decoded bytes evicts least
//! recently used images as soon as completed decodes push the cache over its
//! byte cap. Incrementing `generation` on [`LruImageCache::clear`] ensures
//! entries from an earlier epoch cannot repopulate the cache after navigation.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, Entity, ImageCache, ImageCacheError, ImageCacheItem, RenderImage,
    Resource, Window, hash,
};

/// Default decoded-BGRA budget for general-purpose image caches (16 MiB).
pub const DEFAULT_IMAGE_BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// Decoded-BGRA budget for the Library Grid / Focus view (8 MiB).
pub const GRID_IMAGE_BUDGET_BYTES: usize = 8 * 1024 * 1024;
/// Decoded-BGRA budget for Stores, Deals, News, Recomps, Mods, and Downloads (12 MiB).
pub const STORES_IMAGE_BUDGET_BYTES: usize = 12 * 1024 * 1024;
/// Decoded-BGRA budget for Game Page hero, screenshots, and achievements (14 MiB).
pub const GAME_PAGE_IMAGE_BUDGET_BYTES: usize = 14 * 1024 * 1024;

struct CacheEntry {
    item: ImageCacheItem,
    bytes: usize,
    epoch: u64,
}

fn decoded_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count()).fold(0usize, |acc, ix| {
        acc.saturating_add(image.as_bytes(ix).map_or(0, <[u8]>::len))
    })
}

/// Image cache that keeps at most `capacity` decoded images and at most
/// `max_bytes` of decoded BGRA frame data, evicting the least recently used.
/// Attach with `div().image_cache(cache.clone())`.
pub struct LruImageCache {
    items: HashMap<u64, CacheEntry>,
    order: VecDeque<u64>,
    capacity: usize,
    max_bytes: usize,
    total_bytes: usize,
    generation: u64,
}

impl LruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        Self::with_budget(capacity, DEFAULT_IMAGE_BUDGET_BYTES, cx)
    }

    pub fn with_budget(capacity: usize, max_bytes: usize, cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self {
            items: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(2),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            generation: 0,
        });
        cx.observe_release(&entity, |cache, cx| {
            cache.generation = cache.generation.wrapping_add(1);
            cache.order.clear();
            cache.total_bytes = 0;
            for (_, entry) in cache.items.drain() {
                if let Some(Ok(image)) = entry.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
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

    /// Keep at most `capacity` decoded images from now on, dropping the least
    /// recently used ones that no longer fit. Pass `Some(window)` when called
    /// inside a window update so evicted textures leave the current window's
    /// sprite atlas too.
    pub fn set_capacity(&mut self, capacity: usize, window: Option<&mut Window>, cx: &mut App) {
        self.capacity = capacity.max(2);
        self.sync_decoded_sizes();
        self.evict_excess(None, window, cx);
    }

    /// Drop every cached image from memory and GPU sprite atlases, advancing
    /// the generation so any pre-clear decode is discarded.
    pub fn clear(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.order.clear();
        self.total_bytes = 0;
        for (_, entry) in self.items.drain() {
            if let Some(Ok(image)) = entry.item.get() {
                cx.drop_image(image, window.as_deref_mut());
            }
        }
    }

    fn sync_decoded_sizes(&mut self) {
        for entry in self.items.values_mut() {
            if entry.bytes == 0
                && let Some(Ok(image)) = entry.item.get()
            {
                let bytes = decoded_bytes(&image);
                entry.bytes = bytes;
                self.total_bytes = self.total_bytes.saturating_add(bytes);
            }
        }
    }

    fn evict_key(&mut self, key: u64, window: Option<&mut Window>, cx: &mut App) {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
        }
        if let Some(entry) = self.items.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
            if let Some(Ok(image)) = entry.item.get() {
                cx.drop_image(image, window);
            }
        }
    }

    fn evict_excess(
        &mut self,
        protected: Option<u64>,
        mut window: Option<&mut Window>,
        cx: &mut App,
    ) {
        while self.items.len() > self.capacity
            || (self.total_bytes > self.max_bytes && self.items.len() > 1)
        {
            let victim = self
                .order
                .iter()
                .copied()
                .find(|k| Some(*k) != protected)
                .or_else(|| self.order.front().copied());
            let Some(old) = victim else {
                break;
            };
            if Some(old) == protected && self.items.len() <= 1 {
                break;
            }
            self.evict_key(old, window.as_deref_mut(), cx);
        }
    }

    fn touch(&mut self, key: u64) {
        if let Some(pos) = self.order.iter().rposition(|k| *k == key) {
            if pos + 1 == self.order.len() {
                return;
            }
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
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
            self.sync_decoded_sizes();
            while self.items.len() >= self.capacity
                || (self.total_bytes > self.max_bytes && !self.items.is_empty())
            {
                let Some(old) = self.order.front().copied() else {
                    break;
                };
                self.evict_key(old, Some(window), cx);
            }
            self.items.insert(
                key,
                CacheEntry {
                    item: ImageCacheItem::new(resource, cx),
                    bytes: 0,
                    epoch: generation,
                },
            );
        }

        self.touch(key);
        let result = self.items.get(&key).and_then(|e| e.item.use_image(window));

        if let Some(Ok(ref image)) = result
            && let Some(entry) = self.items.get_mut(&key)
            && entry.bytes == 0
        {
            let bytes = decoded_bytes(image);
            entry.bytes = bytes;
            self.total_bytes = self.total_bytes.saturating_add(bytes);
        }

        self.sync_decoded_sizes();
        self.evict_excess(Some(key), Some(window), cx);
        result
    }
}
