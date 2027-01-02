//! Keep the active invocation on its existing snapshot. The next caller
//! reloads affected slots lazily. Subscribe while holding the state lock
//! so finishing a hook between the decision and await cannot lose a wakeup.
use super::*;
use irori_addon_options::{Owner, Selection, Store};
impl WorkerPool {
    pub(in crate::ext_host) fn invalidate_options(&self, id: &str) {
        let mut state = self.state.lock();
        let PoolState {
            pending_settings,
            spawning,
            workers,
            ..
        } = &mut *state;
        pending_settings.retain(|key| workers.contains_key(key) || spawning.contains_key(key));
        pending_settings.extend(
            workers
                .keys()
                .chain(spawning.keys())
                .filter(|k| k.ext_id == id)
                .cloned(),
        );
    }
    pub(super) async fn resolve_settings(&self, m: &ExtensionManifest) -> Result<Option<Value>> {
        let Some(schema) = m.options.clone() else {
            return Ok(None);
        };
        schema.validate(Owner::Extension)?;
        let id = m.id.clone();
        let user_store = if self.dev_session_grant(&id).is_some() {
            None
        } else {
            self.consent_store()
                .map(|s| Store::new(&s.layout().config_dir, Owner::Extension))
        };
        tokio::task::spawn_blocking(move || {
            let selected = match user_store.map(|store| store.load(&id, &schema)) {
                Some(Ok(s)) => s,
                Some(Err(e)) => {
                    tracing::warn!("extension settings unreadable, using defaults: {e:#}");
                    Selection::default()
                }
                None => Selection::default(),
            };
            Ok(Some(serde_json::to_value(selected.values(&schema))?))
        })
        .await?
    }
}

pub(super) fn configured(
    manifest: &ExtensionManifest,
    bundle: &str,
    settings: Option<Value>,
) -> Value {
    let mut request = build_load_params(manifest, bundle);
    if let Some(Value::Object(wire)) = request.get_mut("manifest") {
        wire.remove("options");
        if let Some(settings) = settings {
            wire.insert("settings".into(), settings);
        }
    }
    request
}

impl PoolState {
    /// A fresh registration and an indexed registration share the same
    /// spawn reservation, without duplicating an indexed bundle.
    pub(super) fn reserve_spawn(
        &mut self,
        key: &WorkerKey,
        reg: impl Into<Arc<RegisteredExtension>>,
        evicted: Option<Arc<WorkerHandle>>,
    ) -> AcquireStep {
        let spawning_notify = Arc::new(Notify::new());
        self.spawning.insert(key.clone(), spawning_notify.clone());
        AcquireStep::Spawn {
            reg: reg.into(),
            evicted,
            spawning_notify,
        }
    }
}
