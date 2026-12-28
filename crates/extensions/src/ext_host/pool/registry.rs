//! Index registered bundles without starting a worker. Both maps are
//! updated under the same pool lock on register, reload and removal.
use super::{ExtensionManifest, RegisteredExtension, WorkerKey, WorkerPool};
use crate::ext_host::DEFAULT_SLOT_ID;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Registry {
    pub(super) entries: BTreeMap<WorkerKey, Arc<RegisteredExtension>>,
    by_event: BTreeMap<String, BTreeSet<WorkerKey>>,
}

impl Registry {
    fn insert(&mut self, key: WorkerKey, entry: RegisteredExtension) {
        self.remove(&key);
        for event in entry.manifest.dispatch_keys() {
            self.by_event.entry(event).or_default().insert(key.clone());
        }
        self.entries.insert(key, Arc::new(entry));
    }

    pub(super) fn remove(&mut self, key: &WorkerKey) {
        if self.entries.remove(key).is_some() {
            self.by_event.retain(|_, candidates| {
                candidates.remove(key);
                !candidates.is_empty()
            });
        }
    }

    pub(super) fn remove_all(&mut self, id: &str) {
        self.entries.retain(|k, _| k.ext_id != id);
        self.by_event.retain(|_, keys| {
            keys.retain(|k| k.ext_id != id);
            !keys.is_empty()
        });
    }
}

impl WorkerPool {
    pub(in crate::ext_host) fn register(
        &self,
        key: WorkerKey,
        manifest: ExtensionManifest,
        source: String,
    ) {
        self.state
            .lock()
            .registered
            .insert(key, RegisteredExtension { manifest, source });
    }

    pub(in crate::ext_host) fn manifest_for(&self, ext_id: &str) -> Option<ExtensionManifest> {
        self.state
            .lock()
            .registered
            .entries
            .iter()
            .find(|(k, _)| k.ext_id == ext_id)
            .map(|(_, entry)| entry.manifest.clone())
    }

    pub(in crate::ext_host) fn registered_manifest(
        &self,
        key: &WorkerKey,
    ) -> Option<ExtensionManifest> {
        self.state
            .lock()
            .registered
            .entries
            .get(key)
            .map(|entry| entry.manifest.clone())
    }

    pub(in crate::ext_host) fn registered_manifests(&self) -> Vec<ExtensionManifest> {
        let state = self.state.lock();
        let mut by_id: BTreeMap<String, ExtensionManifest> = BTreeMap::new();
        for (key, entry) in &state.registered.entries {
            by_id
                .entry(key.ext_id.clone())
                .or_insert_with(|| entry.manifest.clone());
        }
        by_id.into_values().collect()
    }

    pub(in crate::ext_host) fn ui_slot(&self, key: &WorkerKey, slot: &str) -> Option<bool> {
        let state = self.state.lock();
        let reg = &state.registered;
        reg.entries.get(key)?;
        Some(
            reg.by_event
                .get(&format!("ui.slot/{slot}"))
                .is_some_and(|ids| ids.contains(key)),
        )
    }

    pub(in crate::ext_host) fn subscribed(&self, key: &WorkerKey, event: &str) -> bool {
        let state = self.state.lock();
        state
            .registered
            .entries
            .get(key)
            .is_none_or(|r| r.manifest.events.accepts(event))
    }

    pub(in crate::ext_host) fn subscribers(&self, event: &str) -> Vec<ExtensionManifest> {
        let state = self.state.lock();
        let reg = &state.registered;
        reg.by_event
            .get(event)
            .into_iter()
            .flatten()
            .filter(|key| key.slot_id == DEFAULT_SLOT_ID)
            .filter_map(|key| reg.entries.get(key).map(|r| r.manifest.clone()))
            .collect()
    }
}
