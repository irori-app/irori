use std::collections::HashMap;

use irori_core::ExtraInfo;

/// Bounded LRU cache for Steam store-page `ExtraInfo` entries.
pub(crate) struct DetailsCache {
    cap: usize,
    tick: u64,
    entries: HashMap<String, (u64, ExtraInfo)>,
}

impl DetailsCache {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub(crate) fn get(&mut self, key: &str) -> Option<ExtraInfo> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.0 = self.tick;
        Some(entry.1.clone())
    }

    pub(crate) fn insert(&mut self, key: String, value: ExtraInfo) {
        if self.cap == 0 {
            return;
        }
        if !self.entries.contains_key(&key) && self.entries.len() >= self.cap {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, value));
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }
}
