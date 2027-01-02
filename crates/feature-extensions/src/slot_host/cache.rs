//! Bounded LRU in-memory cache of validated declarative UI slot outputs keyed by
//! `(UiSlotKind, scope_key, library_revision)` so `Render::render` never blocks.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use irori_core::{GameId, cmd_spec::CancellationToken};
use irori_extensions::{RenderedSlotSection, UiSlotKind, UiSlotNode, current_os_name};
use serde_json::{Map, Value};

/// Build the JSON payload passed to `invoke_slot_action` for interactive
/// declarative buttons in non-game-page slots.
pub(crate) fn build_slot_action_params(
    slot: UiSlotKind,
    action_id: &str,
    game: Option<(&GameId, &str)>,
) -> Value {
    let mut map = Map::new();
    map.insert("slot".into(), Value::String(slot.as_str().into_owned()));
    map.insert("action_id".into(), Value::String(action_id.to_owned()));
    map.insert("os".into(), Value::String(current_os_name().to_owned()));
    if let Some((id, title)) = game {
        map.insert("runner".into(), Value::String(id.runner.id().to_owned()));
        map.insert("app_name".into(), Value::String(id.app_name.to_string()));
        map.insert("title".into(), Value::String(title.to_owned()));
    }
    Value::Object(map)
}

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

type SlotEntry = (u64, Arc<[RenderedSlotSection]>, u64);

#[derive(Debug, Default)]
struct SlotCacheState {
    capacity: usize,
    revision: u64,
    epoch: u64,
    access_seq: u64,
    entry_count: usize,
    epoch_cancel: CancellationToken,
    /// Two-level map keyed by `UiSlotKind` then `scope_key` so lookups borrow `&str`
    /// with zero heap allocation and return shared `Arc<[RenderedSlotSection]>`.
    entries: HashMap<UiSlotKind, HashMap<String, SlotEntry>>,
    in_flight: HashSet<(SlotCacheKey, u64)>,
}

impl SlotCacheState {
    fn insert_lru(&mut self, key: SlotCacheKey, sections: Arc<[RenderedSlotSection]>) {
        self.access_seq = self.access_seq.wrapping_add(1);
        let seq = self.access_seq;
        let already_present = self
            .entries
            .get(&key.slot)
            .is_some_and(|m| m.contains_key(&key.scope_key));
        if !already_present
            && self.entry_count >= self.capacity
            && let Some((victim_slot, victim_scope)) = self
                .entries
                .iter()
                .flat_map(|(slot, map)| {
                    map.iter()
                        .map(move |(scope, (_, _, used))| (slot, scope, *used))
                })
                .min_by_key(|(_, _, used)| *used)
                .map(|(slot, scope, _)| (slot.clone(), scope.clone()))
            && let Some(map) = self.entries.get_mut(&victim_slot)
            && map.remove(&victim_scope).is_some()
        {
            self.entry_count = self.entry_count.saturating_sub(1);
        }
        let slot_map = self.entries.entry(key.slot).or_default();
        if slot_map
            .insert(key.scope_key, (key.library_revision, sections, seq))
            .is_none()
        {
            self.entry_count += 1;
        }
    }

    fn clear_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch_cancel.cancel();
        self.epoch_cancel = CancellationToken::new();
        self.entries.clear();
        self.entry_count = 0;
        self.in_flight.clear();
    }
}

/// Bounded LRU in-memory cache of validated declarative UI slot outputs keyed by
/// `(UiSlotKind, scope_key, library_revision)` so `Render::render` never blocks.
#[derive(Debug)]
pub struct SlotCache {
    state: Mutex<SlotCacheState>,
    /// Lock-free mirror of `state.entry_count` so empty-cache fast paths skip the mutex.
    len_hint: AtomicUsize,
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
            len_hint: AtomicUsize::new(0),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, SlotCacheState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn capacity(&self) -> usize {
        self.lock_state().capacity
    }

    pub fn len(&self) -> usize {
        self.lock_state().entry_count
    }

    pub fn is_empty(&self) -> bool {
        self.lock_state().entry_count == 0
    }

    /// Lock-free O(1) check returning `true` when the cache has zero entries.
    pub fn is_empty_fast(&self) -> bool {
        self.len_hint.load(Ordering::Acquire) == 0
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
        self.len_hint.store(0, Ordering::Release);
    }

    pub fn invalidate_on_extension_toggle(&self) {
        let mut s = self.lock_state();
        s.clear_epoch();
        self.len_hint.store(0, Ordering::Release);
    }

    pub fn invalidate_slot(&self, slot: UiSlotKind, scope_key: &str) {
        let mut s = self.lock_state();
        if let Some(map) = s.entries.get_mut(&slot)
            && map.remove(scope_key).is_some()
        {
            s.entry_count = s.entry_count.saturating_sub(1);
            self.len_hint.store(s.entry_count, Ordering::Release);
        }
        s.in_flight
            .retain(|(k, _)| !(k.slot == slot && k.scope_key == scope_key));
    }

    pub fn get(&self, slot: UiSlotKind, scope_key: &str) -> Vec<RenderedSlotSection> {
        let rev = self.revision();
        self.get_arc(slot, scope_key, rev)
            .map(|arc| arc.to_vec())
            .unwrap_or_default()
    }

    /// Zero-allocation key lookup returning a shared `Arc` slice (no deep clone of slot trees).
    pub fn get_arc(
        &self,
        slot: UiSlotKind,
        scope_key: &str,
        library_revision: u64,
    ) -> Option<Arc<[RenderedSlotSection]>> {
        if self.is_empty_fast() {
            return None;
        }
        let mut s = self.lock_state();
        s.access_seq = s.access_seq.wrapping_add(1);
        let seq = s.access_seq;
        let map = s.entries.get_mut(&slot)?;
        let (rev, sections, used) = map.get_mut(scope_key)?;
        if *rev != library_revision {
            return None;
        }
        *used = seq;
        Some(Arc::clone(sections))
    }

    pub fn get_entry(&self, key: &SlotCacheKey) -> Option<Vec<RenderedSlotSection>> {
        self.get_arc(key.slot.clone(), &key.scope_key, key.library_revision)
            .map(|arc| arc.to_vec())
    }

    pub fn insert(&self, key: SlotCacheKey, sections: Vec<RenderedSlotSection>) {
        let mut s = self.lock_state();
        s.insert_lru(key, Arc::from(sections));
        self.len_hint.store(s.entry_count, Ordering::Release);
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
        let cur_rev = s.revision;
        let Some(map) = s.entries.get_mut(&slot) else {
            return false;
        };
        let Some((rev, sections, _)) = map.get_mut(scope_key) else {
            return false;
        };
        if *rev != cur_rev {
            return false;
        }
        if let Some(pos) = sections.iter().position(|sec| sec.ext_id == ext_id) {
            let mut updated = sections.to_vec();
            if let Some(sec) = updated.get_mut(pos) {
                sec.node = node;
            }
            *sections = Arc::from(updated);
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
        if s.entries
            .get(&key.slot)
            .and_then(|m| m.get(&key.scope_key))
            .is_some_and(|(rev, _, _)| *rev == key.library_revision)
        {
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
        s.insert_lru(key, Arc::from(sections));
        self.len_hint.store(s.entry_count, Ordering::Release);
        true
    }
}
