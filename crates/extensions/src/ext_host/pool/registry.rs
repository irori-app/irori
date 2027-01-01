//! Index registered bundles without starting a worker. Both maps are
//! updated under the same pool lock on register, reload and removal.
use super::{ExtensionManifest, RegisteredExtension, WorkerHandle, WorkerKey, WorkerPool};
use crate::ext_host::DEFAULT_SLOT_ID;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Registry {
    pub(super) messages: super::peers::Messages,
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
            self.messages.remove(&key.ext_id);
            self.by_event.retain(|_, candidates| {
                candidates.remove(key);
                !candidates.is_empty()
            });
        }
    }

    pub(super) fn remove_all(&mut self, id: &str) {
        self.messages.remove(id);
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
        source: impl Into<Option<String>>,
    ) {
        self.state.lock().registered.insert(
            key,
            RegisteredExtension {
                manifest,
                source: source.into(),
            },
        );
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

    pub(in crate::ext_host) fn ui_event(
        &self,
        key: &WorkerKey,
        event: &str,
        slot: &str,
    ) -> Option<bool> {
        let state = self.state.lock();
        let reg = &state.registered;
        reg.entries.get(key)?;
        Some(
            reg.by_event
                .get(&format!("{event}/{slot}"))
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

fn reported_mask(reply: &serde_json::Value) -> Option<u8> {
    let bits = reply.get("observed_v1")?.as_u64()?;
    (bits < 128).then_some(bits as u8)
}

impl Registry {
    pub(super) fn negotiate(
        &mut self,
        handle: &WorkerHandle,
        reg: &RegisteredExtension,
        reply: &serde_json::Value,
    ) {
        if reg.manifest.events.is_legacy()
            && let Some(bits) = reported_mask(reply)
        {
            handle
                .observed
                .get_or_init(|| std::sync::atomic::AtomicU8::new(bits));
            self.learn(&handle.key, bits);
        }
    }

    fn learn(&mut self, key: &WorkerKey, bits: u8) {
        let Some(reg) = self.entries.get(key) else {
            return;
        };
        if !reg.manifest.events.is_legacy() {
            return;
        }
        // Rebuild only this account's permitted keys. A hook registered
        // after the bundle loads can become eligible, never gain privileges.
        for event in reg.manifest.dispatch_keys() {
            let name = event.split('/').next().unwrap_or_default();
            if bits & irori_helper_ipc::extension_events::observed_hook_bit(name) != 0 {
                self.by_event.entry(event).or_default().insert(key.clone());
            } else if let Some(group) = self.by_event.get_mut(&event) {
                group.remove(key);
                if group.is_empty() {
                    self.by_event.remove(&event);
                }
            }
        }
    }
}

impl WorkerPool {
    pub(in crate::ext_host) fn decode_hook(
        &self,
        handle: &Arc<WorkerHandle>,
        mut reply: serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        let Some(mask) = handle.observed.get() else {
            return Ok(reply);
        };
        if let Some(bits) = reported_mask(&reply) {
            // Registration in QuickJS is additive. Concurrent replies may
            // arrive out of order. Only touch the index when new bits appear.
            let previous = mask.fetch_or(bits, std::sync::atomic::Ordering::Relaxed);
            if bits & !previous != 0 {
                let mut state = self.state.lock();
                if state
                    .workers
                    .get(&handle.key)
                    .is_some_and(|entry| Arc::ptr_eq(&entry.handle, handle))
                {
                    state
                        .registered
                        .learn(&handle.key, mask.load(std::sync::atomic::Ordering::Relaxed));
                }
            }
        }
        reply
            .get_mut("result")
            .map(serde_json::Value::take)
            .ok_or_else(|| anyhow::anyhow!("missing legacy hook result"))
    }
}
