//! Dynamic store registry handle on [`Backend`] (`stores: RwLock<BTreeMap<Runner, DynStore>>`).
//!
//! Keeps `crates/services` free of compile-time `crates/store-*` dependencies
//! while supporting startup and runtime registration/unregistration of
//! extension-provided `DynStore` adapters and tracking `PendingConsent` state.

use std::collections::HashSet;

use anyhow::Result;
use irori_core::{Event, GameId, Runner, StoreDescriptor};
use irori_settings_schema::DynStore;

use crate::Backend;

/// Outcome of [`StoreRegistryHandle::unregister_store`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnregisterStoreResult {
    /// Store was removed after cancelling/awaiting active downloads and
    /// hibernating its extension worker.
    Unregistered,
    /// Refused/deferred because at least one game for this store is currently
    /// tracked in `Backend::running`.
    DeferredRunningGames(Vec<GameId>),
    /// No store was registered for the given runner.
    NotRegistered,
}

/// Sub-handle for managing dynamic [`DynStore`] registration and descriptors on [`Backend`].
#[derive(Clone)]
pub struct StoreRegistryHandle {
    backend: Backend,
}

impl StoreRegistryHandle {
    pub(crate) fn new(backend: Backend) -> Self {
        Self { backend }
    }

    /// Initialise `store` locally (`Store::init()`, disk only) and insert it
    /// into the registry. If startup already signaled `stores_ready`, rebuilds
    /// the library, notifies account observers, and wakes `download_worker`.
    pub async fn register_store(&self, store: DynStore) -> Result<()> {
        let runner = store.runner();
        store.init().await?;
        self.backend.stores.write().insert(runner.clone(), store);
        if let Some(ext_id) = runner.extension_id() {
            self.backend
                .pending_consent_extensions
                .write()
                .remove(ext_id);
        }
        if self.backend.stores_ready() {
            self.backend.rebuild_library();
            self.backend.bus.emit(Event::AccountChanged(runner));
            self.backend.downloads_wake.notify_one();
        }
        Ok(())
    }

    /// Unregister `runner`, refusing/deferring while any game for that store is
    /// running. Cancels and awaits active downloads for `runner` before
    /// removing it from the map and triggering extension worker hibernation.
    pub async fn unregister_store(&self, runner: &Runner) -> Result<UnregisterStoreResult> {
        let running = self.running_for(runner);
        if !running.is_empty() {
            return Ok(UnregisterStoreResult::DeferredRunningGames(running));
        }
        if !self.backend.stores.read().contains_key(runner) {
            return Ok(UnregisterStoreResult::NotRegistered);
        }
        self.backend.cancel_and_await_store_downloads(runner).await;
        let running = self.running_for(runner);
        if !running.is_empty() {
            return Ok(UnregisterStoreResult::DeferredRunningGames(running));
        }
        if self.backend.stores.write().remove(runner).is_none() {
            return Ok(UnregisterStoreResult::NotRegistered);
        }
        if let Some(ext_id) = runner.extension_id()
            && let Err(e) = self.backend.ext_host.unload_extension(ext_id).await
        {
            tracing::warn!(
                ext_id,
                "hibernating extension worker during unregister_store: {e:#}"
            );
        }
        self.backend.forget_expired_login(runner);
        self.backend.rebuild_library();
        self.backend.bus.emit(Event::AccountChanged(runner.clone()));
        Ok(UnregisterStoreResult::Unregistered)
    }

    /// Descriptor of a registered store, if present.
    pub fn descriptor(&self, runner: &Runner) -> Option<StoreDescriptor> {
        self.backend.store(runner).map(|s| s.descriptor())
    }

    /// Descriptors of every currently registered store, in runner order.
    pub fn descriptors(&self) -> Vec<StoreDescriptor> {
        self.backend
            .stores
            .read()
            .values()
            .map(|s| s.descriptor())
            .collect()
    }

    /// Mark or clear an extension ID as awaiting user consent (`PendingConsent`).
    /// Downloads and shortcut/Sunshine entries for pending extensions are held
    /// rather than failed or pruned.
    pub fn set_pending_consent(&self, ext_id: &str, pending: bool) {
        let trimmed = ext_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut set = self.backend.pending_consent_extensions.write();
        if pending {
            set.insert(trimmed.to_string());
        } else {
            let removed = set.remove(trimmed);
            drop(set);
            if removed {
                self.backend.downloads_wake.notify_one();
            }
        }
    }

    /// Snapshot of extension IDs currently in `PendingConsent`.
    pub fn pending_consent_extensions(&self) -> HashSet<String> {
        self.backend.pending_consent_extensions.read().clone()
    }

    fn running_for(&self, runner: &Runner) -> Vec<GameId> {
        self.backend
            .running
            .lock()
            .keys()
            .filter(|id| &id.runner == runner)
            .cloned()
            .collect()
    }
}

fn runtime_holds_download(host: &irori_extensions::ExtHostManager, runner: &Runner) -> bool {
    runner.extension_id().is_some() && (host.is_suppressed() || host.host_failure().is_some())
}

impl Backend {
    pub(crate) fn is_extension_download_held(&self, runner: &Runner) -> bool {
        let Some(ext_id) = runner.extension_id() else {
            return false;
        };
        self.boot_guard.is_suppressed()
            || runtime_holds_download(&self.ext_host, runner)
            || self.pending_consent_extensions.read().contains(ext_id)
    }
    /// Cancel every queued/paused download belonging to `runner` (keeping
    /// partial files) and cancel + await completion of any currently running
    /// download for `runner` before unregistering its store.
    pub(crate) async fn cancel_and_await_store_downloads(&self, runner: &Runner) {
        let (wait_rx, cleared_ids, changed) = {
            let mut q = self.downloads.lock();
            let running_id = q
                .running
                .as_ref()
                .filter(|r| &r.id.runner == runner)
                .map(|r| r.id.clone());
            let mut wait_rx = None;
            let mut changed = false;
            if let Some(r) = q.running.as_mut().filter(|r| &r.id.runner == runner) {
                r.stop = Some(crate::downloads::StopReason::Cancel { keep_files: true });
                r.cancel.cancel();
                wait_rx = Some(r.done.subscribe());
                changed = true;
            }
            let mut cleared_ids = Vec::new();
            let mut idx = 0;
            while idx < q.active.len() {
                let item = &q.active[idx];
                if &item.id.runner == runner && running_id.as_ref() != Some(&item.id) {
                    let removed = q.active.remove(idx);
                    cleared_ids.push(removed.id.clone());
                    q.finish(removed, crate::downloads::DownloadState::Canceled, None);
                    changed = true;
                } else {
                    idx += 1;
                }
            }
            if q.active.is_empty() {
                q.paused = false;
            }
            if changed {
                q.save();
            }
            (wait_rx, cleared_ids, changed)
        };
        for id in &cleared_ids {
            self.statuses.clear(id);
        }
        if changed {
            self.bus.emit(Event::DownloadQueueChanged);
        }
        if let Some(mut rx) = wait_rx
            && rx.wait_for(|&done| done).await.is_err()
        {
            tracing::debug!(
                runner = runner.id(),
                "download completion channel closed before signaling"
            );
        }
    }
}

#[cfg(test)]
#[path = "store_registry_tests.rs"]
mod tests;
