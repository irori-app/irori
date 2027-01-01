//! Reserve the same pool and startup budget as an ordinary worker.
use super::*;

impl SpawningGuard {
    pub(super) fn disarm(&mut self) {
        self.key = None;
    }
}

impl Drop for SpawningGuard {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let mut state = self.pool.state.lock();
            state.spawning.remove(&key);
            state.pending_settings.remove(&key);
            drop(state);
            self.notify.notify_waiters();
            self.pool.pool_notify.notify_waiters();
        }
    }
}

impl WorkerPool {
    pub(in crate::ext_host) async fn probe_dev_edit(
        self: &Arc<Self>,
        manifest: &ExtensionManifest,
        source: &str,
    ) -> Result<()> {
        if let Some(consent) = self.consent_store() {
            consent.ensure_allowed(&manifest.id, &manifest.version)?;
        }
        let key = WorkerKey::new(manifest.id.clone(), "@irori/dev-check");
        let _reservation = {
            let mut state = self.state.lock();
            if state.workers.len() + state.spawning.len() >= self.config.max_active_workers.max(1)
                || state.spawning.contains_key(&key)
                || state.workers.contains_key(&key)
            {
                bail!("development check needs a free worker. Retry after an extension hibernates");
            }
            let notify = Arc::new(Notify::new());
            state.spawning.insert(key.clone(), notify.clone());
            SpawningGuard {
                pool: self.clone(),
                key: Some(key.clone()),
                notify,
            }
        };
        let settings = if let Some(schema) = &manifest.options {
            schema.validate(irori_addon_options::Owner::Extension)?;
            Some(serde_json::to_value(
                irori_addon_options::Selection::default().values(schema),
            )?)
        } else {
            None
        };
        let request = acquire::configured(manifest, source, settings);
        let _permit = self.spawn_semaphore.acquire().await?;
        let worker = self.factory.spawn(&key).await?;
        let handle = WorkerHandle::from_spawned(key, manifest.clone(), worker, None, None);
        let result = handle
            .client
            .call("load_extension", request, LOAD_RPC_TIMEOUT)
            .await;
        handle.shutdown().await;
        result.map(|_| ()).map_err(RpcCallError::into_anyhow)
    }
}
