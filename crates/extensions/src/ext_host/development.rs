//! Development grants and file subscriptions live only in this host.
use super::*;
use irori_core_io::fs_watch::WatchGuard;

#[derive(Default)]
pub(super) struct Sessions {
    watches: Mutex<BTreeMap<String, WatchGuard>>,
    projects: Mutex<BTreeMap<String, Arc<DevProject>>>,
    edit: tokio::sync::Mutex<()>,
}

impl Sessions {
    pub(super) fn stop_watches(&self) {
        self.watches.lock().clear();
    }
}

pub struct DevProject {
    pub dir: PathBuf,
    pub manifest: ExtensionManifest,
    pub source: String,
}

impl ExtHostManager {
    pub fn dev_project(&self, id: &str) -> Option<Arc<DevProject>> {
        self.dev_sessions.projects.lock().get(id).cloned()
    }
    pub fn set_dev_project(&self, project: Arc<DevProject>) {
        self.dev_sessions
            .projects
            .lock()
            .insert(project.manifest.id.clone(), project);
    }
    pub fn set_dev_session_grant(&self, grant: ExtensionGrant) {
        self.pool.set_dev_session_grant(grant);
    }
    pub fn clear_dev_session_grant(&self, ext_id: &str) {
        self.pool.clear_dev_session_grant(ext_id);
        self.dev_sessions.watches.lock().remove(ext_id);
        self.dev_sessions.projects.lock().remove(ext_id);
    }
    pub fn dev_session_grant(&self, ext_id: &str) -> Option<ExtensionGrant> {
        self.pool.dev_session_grant(ext_id)
    }
    pub fn dev_session_extensions(&self) -> Vec<(ExtensionManifest, ExtensionGrant)> {
        self.pool
            .dev_session_grants()
            .into_iter()
            .filter_map(|g| Some((self.pool.manifest_for(&g.ext_id)?, g)))
            .collect()
    }
    pub async fn dev_edit(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.dev_sessions.edit.lock().await
    }
    pub fn watch_dev_session(&self, id: &str, watch: WatchGuard) -> bool {
        let mut watches = self.dev_sessions.watches.lock();
        if self.is_suppressed() || self.dev_session_grant(id).is_none() {
            return false;
        }
        watches.insert(id.to_owned(), watch);
        true
    }
    pub async fn probe_dev_edit(&self, manifest: &ExtensionManifest, source: &str) -> Result<()> {
        if self.is_suppressed()
            || self.is_auto_disabled(&manifest.id)
            || self.dev_session_grant(&manifest.id).is_none()
        {
            bail!("inactive --ext-dev session");
        }
        self.pool.probe_dev_edit(manifest, source).await
    }
}
