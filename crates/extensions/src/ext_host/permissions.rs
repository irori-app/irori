//! Permission declarations. Absent flags preserve the legacy manifest fingerprint.
use serde::{Deserialize, Serialize};

/// Default-deny capability manifest matching `crates/ext-host/src/manifest.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPermissions {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub library_read: bool,
    #[serde(default)]
    pub metadata_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_events: bool,
    #[serde(default)]
    pub pre_launch_hook: bool,
    #[serde(default)]
    pub store_adapter: bool,
    #[serde(default)]
    pub ui_slots: Vec<String>,
    #[serde(default)]
    pub kv: bool,
    #[serde(default)]
    pub secrets: bool,
    #[serde(default)]
    pub fs_read_roots: Vec<String>,
    #[serde(default)]
    pub launch_uri_schemes: Vec<String>,
    #[serde(default)]
    pub multi_account: bool,
    /// Optional, mutually approved peers. Each entry binds the other id and major version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<String>,
}

impl super::ExtHostManager {
    /// Recheck the current registration before serving a data request. Mutating
    /// calls also require durable approval of the current version, so a Studio
    /// preview or a development session cannot modify the user's collection.
    /// Call off the foreground thread.
    pub fn accepts_data_call(&self, ctx: &super::ReverseRpcContext, method: &str) -> bool {
        let id = &ctx.key.ext_id;
        if self.is_suppressed() || self.is_auto_disabled(id) || !self.enabled.lock().contains(id) {
            return false;
        }
        let Some(manifest) = self.registered_manifest(&ctx.key) else {
            return false;
        };
        if manifest.version != ctx.manifest.version
            || manifest.id != *id
            || !crate::host_api::library::authorized(&manifest.permissions, method)
        {
            return false;
        }
        if matches!(
            method,
            "host.library.list"
                | "host.library.get"
                | "host.collections.list"
                | "host.achievements.list"
                | "host.sessions.list"
                | "host.downloads.list"
        ) {
            return true;
        }
        if self.pool.dev_session_grant(id).is_some() {
            return false;
        }
        self.consent_store().is_some_and(|store| {
            store.ensure_allowed(id, &manifest.version).is_ok()
                && store.read_grant(id).ok().flatten().is_some_and(|g| {
                    g.check_manifest(&manifest).is_ok()
                        && crate::host_api::library::authorized(&g.granted_permissions, method)
                })
        })
    }
}
