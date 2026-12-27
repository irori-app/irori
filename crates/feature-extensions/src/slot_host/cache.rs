//! Bounded LRU in-memory cache of validated declarative UI slot outputs keyed by
//! `(UiSlotKind, scope_key, library_revision)` so `Render::render` never blocks.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use irori_core::process::CancellationToken;
use irori_extensions::{RenderedSlotSection, UiSlotKind, UiSlotNode};

/// Maximum cached `(slot, scope_key, library_revision)` entries retained in memory.
pub const MAX_SLOT_CACHE_ENTRIES: usize = 128;

/// Cache key identifying a rendered extension UI slot surface for a library revision.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SlotCacheKey {
    pub slot: UiSlotKind,
    pub scope_key: String,
    pub library_revision: u64,
}

impl SlotCacheKey {
    pub fn new(slot: UiSlotKind, scope_key: impl Into<String>, library_revision: u64) -> Self {
        Self {
            slot,
            scope_key: scope_key.into(),
            library_revision,
        }
    }
}

#[derive(Debug, Default)]
struct SlotCacheState {
    capacity: usize,
    revision: u64,
    epoch: u64,
    access_seq: u64,
    epoch_cancel: CancellationToken,
    entries: HashMap<SlotCacheKey, (Vec<RenderedSlotSection>, u64)>,
    in_flight: HashSet<(SlotCacheKey, u64)>,
}

impl SlotCacheState {
    fn insert_lru(&mut self, key: SlotCacheKey, sections: Vec<RenderedSlotSection>) {
        self.access_seq = self.access_seq.wrapping_add(1);
        let seq = self.access_seq;
        if !self.entries.contains_key(&key)
            && self.entries.len() >= self.capacity
            && let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&victim);
        }
        self.entries.insert(key, (sections, seq));
    }

    fn clear_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch_cancel.cancel();
        self.epoch_cancel = CancellationToken::new();
        self.entries.clear();
        self.in_flight.clear();
    }
}

/// Bounded LRU in-memory cache of validated declarative UI slot outputs keyed by
/// `(UiSlotKind, scope_key, library_revision)` so `Render::render` never blocks.
#[derive(Debug)]
pub struct SlotCache {
    state: Mutex<SlotCacheState>,
}

impl Default for SlotCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SlotCache {
    pub fn new() -> Self {
        Self::with_capacity(MAX_SLOT_CACHE_ENTRIES)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            state: Mutex::new(SlotCacheState {
                capacity: capacity.max(1),
                ..Default::default()
            }),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, SlotCacheState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn capacity(&self) -> usize {
        self.lock_state().capacity
    }

    pub fn len(&self) -> usize {
        self.lock_state().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock_state().entries.is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.lock_state().revision
    }

    pub fn epoch(&self) -> u64 {
        self.lock_state().epoch
    }

    pub fn invalidate(&self, next_revision: u64) {
        let mut s = self.lock_state();
        s.revision = next_revision;
        s.clear_epoch();
    }

    pub fn invalidate_on_extension_toggle(&self) {
        self.lock_state().clear_epoch();
    }

    pub fn invalidate_slot(&self, slot: UiSlotKind, scope_key: &str) {
        let mut s = self.lock_state();
        s.entries
            .retain(|k, _| !(k.slot == slot && k.scope_key == scope_key));
        s.in_flight
            .retain(|(k, _)| !(k.slot == slot && k.scope_key == scope_key));
    }

    pub fn get(&self, slot: UiSlotKind, scope_key: &str) -> Vec<RenderedSlotSection> {
        let key = SlotCacheKey::new(slot, scope_key, self.revision());
        self.get_entry(&key).unwrap_or_default()
    }

    pub fn get_entry(&self, key: &SlotCacheKey) -> Option<Vec<RenderedSlotSection>> {
        let mut s = self.lock_state();
        s.access_seq = s.access_seq.wrapping_add(1);
        let seq = s.access_seq;
        s.entries.get_mut(key).map(|(sections, used)| {
            *used = seq;
            sections.clone()
        })
    }

    pub fn insert(&self, key: SlotCacheKey, sections: Vec<RenderedSlotSection>) {
        self.lock_state().insert_lru(key, sections);
    }

    /// Replace the cached [`UiSlotNode`] for `ext_id` in `(slot, scope_key)`
    /// at the current revision after an interactive `ui.action` returns an
    /// updated tree.
    pub fn replace_section_node(
        &self,
        slot: UiSlotKind,
        scope_key: &str,
        ext_id: &str,
        node: UiSlotNode,
    ) -> bool {
        let mut s = self.lock_state();
        let key = SlotCacheKey::new(slot, scope_key, s.revision);
        let Some((sections, _)) = s.entries.get_mut(&key) else {
            return false;
        };
        if let Some(sec) = sections.iter_mut().find(|sec| sec.ext_id == ext_id) {
            sec.node = node;
            true
        } else {
            false
        }
    }

    /// Begin a deduplicated background fetch for `key`, returning the active
    /// cache epoch and a [`CancellationToken`] cancelled automatically if the
    /// cache is invalidated mid-flight.
    pub fn begin_fetch(&self, key: &SlotCacheKey) -> Option<(u64, CancellationToken)> {
        let mut s = self.lock_state();
        if s.entries.contains_key(key) {
            return None;
        }
        let epoch = s.epoch;
        if s.in_flight.insert((key.clone(), epoch)) {
            Some((epoch, s.epoch_cancel.clone()))
        } else {
            None
        }
    }

    pub fn finish_fetch(
        &self,
        key: SlotCacheKey,
        fetch_epoch: u64,
        sections: Vec<RenderedSlotSection>,
    ) -> bool {
        let mut s = self.lock_state();
        s.in_flight.remove(&(key.clone(), fetch_epoch));
        if s.epoch != fetch_epoch {
            return false;
        }
        s.insert_lru(key, sections);
        true
    }
}
