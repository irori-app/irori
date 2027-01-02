//! Single non-generic table-driven reverse-RPC operation specification,
//! per-invocation `GestureToken` gate (120 s TTL), and on-demand
//! `optional_permissions` prompt hook.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use irori_addon_options::{ExtensionPermissions, LibraryReadScope, LibraryWriteScope};
use parking_lot::Mutex;
use serde_json::Value;

/// Maximum lifetime of a user-interaction gesture token.
pub const GESTURE_TOKEN_TTL: Duration = Duration::from_secs(120);

/// Gesture requirement for a host operation.
#[derive(Clone, Copy)]
pub(crate) enum GestureRule {
    None,
    Required,
}

impl GestureRule {
    pub fn needs_gesture(self, _params: &Value) -> bool {
        matches!(self, Self::Required)
    }
}

/// Which subsystem handles a validated operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpTarget {
    Ping,
    HttpFetch,
    Kv,
    StorageGame,
    Ids,
    Secrets,
    Settings,
    Fs,
    Data,
    Library,
}

/// Static table entry governing permission gate, gesture gate, optional
/// permission key, and dispatch target for a host reverse-RPC method.
pub(crate) struct OpSpec {
    pub method: &'static str,
    pub gate: fn(&ExtensionPermissions, &Value) -> bool,
    pub gesture: GestureRule,
    pub optional_perm: Option<&'static str>,
    pub target: OpTarget,
}

/// Tracks live per-`(ext_id, invocation_id)` user gesture tokens so concurrent
/// background events can never borrow a click's gesture.
#[derive(Default)]
pub(crate) struct GestureRegistry {
    active: Mutex<BTreeMap<(String, String), Instant>>,
}

impl GestureRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a gesture token bound strictly to `(ext_id, invocation_id)` with
    /// a 120 s TTL, returning an RAII guard that revokes it on drop.
    pub fn grant(
        self: &Arc<Self>,
        ext_id: impl Into<String>,
        invocation_id: impl Into<String>,
    ) -> GestureGuard {
        let key = (ext_id.into(), invocation_id.into());
        let expires = Instant::now() + GESTURE_TOKEN_TTL;
        let mut map = self.active.lock();
        let now = Instant::now();
        map.retain(|_, exp| *exp > now);
        map.insert(key.clone(), expires);
        GestureGuard {
            registry: Arc::clone(self),
            key,
        }
    }

    /// True if `(ext_id, invocation_id)` holds an unexpired user gesture token.
    pub fn has_valid(&self, ext_id: &str, invocation_id: Option<&str>) -> bool {
        let Some(inv) = invocation_id else {
            return false;
        };
        let now = Instant::now();
        let mut map = self.active.lock();
        match map.get(&(ext_id.to_owned(), inv.to_owned())) {
            Some(&exp) if exp > now => true,
            Some(_) => {
                map.remove(&(ext_id.to_owned(), inv.to_owned()));
                false
            }
            None => false,
        }
    }

    /// Revoke all tokens belonging to `ext_id` (called on disable/stop).
    pub fn revoke_ext(&self, ext_id: &str) {
        self.active.lock().retain(|(id, _), _| id != ext_id);
    }
}

/// RAII token guard clearing `(ext_id, invocation_id)` when an invocation ends.
pub(crate) struct GestureGuard {
    registry: Arc<GestureRegistry>,
    key: (String, String),
}

impl Drop for GestureGuard {
    fn drop(&mut self) {
        self.registry.active.lock().remove(&self.key);
    }
}

/// Async prompt hook for `optional_permissions` (`(ext_id, perm_key) -> granted`).
pub type OptionalPermissionPrompt =
    Arc<dyn Fn(String, String) -> BoxFuture<'static, bool> + Send + Sync>;

/// Runtime cache of optional permissions approved by the user in this session.
#[derive(Default)]
pub(crate) struct OptionalGrants {
    granted: Mutex<BTreeMap<String, BTreeSet<String>>>,
}

impl OptionalGrants {
    pub fn is_granted(&self, ext_id: &str, perm: &str) -> bool {
        self.granted
            .lock()
            .get(ext_id)
            .is_some_and(|set| set.contains(perm))
    }

    pub fn record(&self, ext_id: &str, perm: &str) {
        self.granted
            .lock()
            .entry(ext_id.to_owned())
            .or_default()
            .insert(perm.to_owned());
    }

    pub fn clear_ext(&self, ext_id: &str) {
        self.granted.lock().remove(ext_id);
    }
}

fn allow_always(_: &ExtensionPermissions, _: &Value) -> bool {
    true
}
fn has_hosts(p: &ExtensionPermissions, _: &Value) -> bool {
    !p.hosts.is_empty()
}
fn has_kv(p: &ExtensionPermissions, _: &Value) -> bool {
    p.kv
}
fn has_secrets(p: &ExtensionPermissions, _: &Value) -> bool {
    p.secrets
}
fn has_fs_read(p: &ExtensionPermissions, _: &Value) -> bool {
    !p.fs_read_roots.is_empty()
}
fn has_read_games(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_read(LibraryReadScope::Games)
}
fn has_read_stats(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_read(LibraryReadScope::Activity) || p.has_library_read(LibraryReadScope::Playtime)
}
fn has_lib_update(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Favourite)
        || p.has_library_write(LibraryWriteScope::Rating)
}
fn has_any_lib_write(p: &ExtensionPermissions, _: &Value) -> bool {
    !p.library_write_scopes.is_empty()
        || (p.has_library_read(LibraryReadScope::Games)
            && (p.library_write
                || p.metadata_write
                || p.collections_write
                || p.sessions_write
                || p.achievements_write))
}
fn has_read_collections(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_read_collections()
}
fn has_write_collections(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Categories)
}
fn has_write_structure(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Structure)
}
fn has_read_sessions(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_read_sessions()
}
fn has_write_sessions(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Playtime)
}
fn has_read_achievements(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_read_achievements()
}
fn has_write_achievements(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Achievements)
}
fn has_write_unlocks(p: &ExtensionPermissions, _: &Value) -> bool {
    p.has_library_write(LibraryWriteScope::Unlocks)
}
fn has_read_downloads(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_read_downloads()
}
fn has_control_downloads(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_control_downloads()
}
fn has_observe_launch(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_observe_launch()
}
fn has_control_launch(p: &ExtensionPermissions, _: &Value) -> bool {
    p.can_control_launch()
}
fn has_data_decl(p: &ExtensionPermissions, _: &Value) -> bool {
    !p.data.is_empty()
}
fn has_ext_read(p: &ExtensionPermissions, _: &Value) -> bool {
    !p.extensions.read.is_empty()
}

/// Canonical table of host reverse-RPC operations routed by [`super::HostCapabilities`].
pub(crate) const OPS_SPEC: &[OpSpec] = &[
    OpSpec {
        method: "host.ping",
        gate: allow_always,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Ping,
    },
    OpSpec {
        method: "host.http.fetch",
        gate: has_hosts,
        gesture: GestureRule::None,
        optional_perm: Some("hosts"),
        target: OpTarget::HttpFetch,
    },
    OpSpec {
        method: "net.fetch",
        gate: has_hosts,
        gesture: GestureRule::None,
        optional_perm: Some("hosts"),
        target: OpTarget::HttpFetch,
    },
    // KV / per-game storage / external IDs
    OpSpec {
        method: "host.kv.get",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Kv,
    },
    OpSpec {
        method: "host.kv.set",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Kv,
    },
    OpSpec {
        method: "host.kv.delete",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Kv,
    },
    OpSpec {
        method: "host.kv.list",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Kv,
    },
    OpSpec {
        method: "host.storage.game.get",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::StorageGame,
    },
    OpSpec {
        method: "host.storage.game.set",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::StorageGame,
    },
    OpSpec {
        method: "host.storage.game.delete",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::StorageGame,
    },
    OpSpec {
        method: "host.storage.game.list",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::StorageGame,
    },
    OpSpec {
        method: "host.ids.get",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Ids,
    },
    OpSpec {
        method: "host.ids.set",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Ids,
    },
    OpSpec {
        method: "host.ids.delete",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Ids,
    },
    OpSpec {
        method: "host.ids.find",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Ids,
    },
    OpSpec {
        method: "host.ids.list",
        gate: has_kv,
        gesture: GestureRule::None,
        optional_perm: Some("kv"),
        target: OpTarget::Ids,
    },
    // Secrets & settings
    OpSpec {
        method: "host.secrets.get",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Secrets,
    },
    OpSpec {
        method: "host.secrets.set",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Secrets,
    },
    OpSpec {
        method: "host.secrets.delete",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Secrets,
    },
    OpSpec {
        method: "host.secrets.list",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Secrets,
    },
    OpSpec {
        method: "host.secrets.has",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Secrets,
    },
    OpSpec {
        method: "host.settings.get",
        gate: allow_always,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Settings,
    },
    OpSpec {
        method: "host.settings.all",
        gate: allow_always,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Settings,
    },
    OpSpec {
        method: "host.settings.get_secret",
        gate: has_secrets,
        gesture: GestureRule::None,
        optional_perm: Some("secrets"),
        target: OpTarget::Settings,
    },
    // Legacy confined read-only FS
    OpSpec {
        method: "host.fs.read",
        gate: has_fs_read,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Fs,
    },
    OpSpec {
        method: "host.fs.list",
        gate: has_fs_read,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Fs,
    },
    OpSpec {
        method: "host.fs.stat",
        gate: has_fs_read,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Fs,
    },
    // Zero-wake PublishedDataStore
    OpSpec {
        method: "host.data.set",
        gate: has_data_decl,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Data,
    },
    OpSpec {
        method: "host.data.set_game",
        gate: has_data_decl,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Data,
    },
    OpSpec {
        method: "host.data.set_many",
        gate: has_data_decl,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Data,
    },
    OpSpec {
        method: "host.data.publish_list",
        gate: has_data_decl,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Data,
    },
    OpSpec {
        method: "host.data.read",
        gate: has_ext_read,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Data,
    },
    // Library reads & writes
    OpSpec {
        method: "host.library.list",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.games"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.query",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.games"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.get",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.games"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.selected",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.games"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.stats_period",
        gate: has_read_stats,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.activity"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.update",
        gate: has_lib_update,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.favourite"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.apply_batch",
        gate: has_any_lib_write,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.undo",
        gate: has_any_lib_write,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.library.undo_list",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: None,
        target: OpTarget::Library,
    },
    // Categories, Smart Categories, Statuses
    OpSpec {
        method: "host.collections.list",
        gate: has_read_collections,
        gesture: GestureRule::None,
        optional_perm: Some("collections_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.collections.update",
        gate: has_write_collections,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.categories"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.categories.list",
        gate: has_read_collections,
        gesture: GestureRule::None,
        optional_perm: Some("collections_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.categories.update",
        gate: has_write_collections,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.categories"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.categories.create",
        gate: has_write_structure,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.categories.rename",
        gate: has_write_structure,
        gesture: GestureRule::Required,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.categories.delete",
        gate: has_write_structure,
        gesture: GestureRule::Required,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.smart_categories.list",
        gate: has_read_collections,
        gesture: GestureRule::None,
        optional_perm: Some("collections_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.smart_categories.create",
        gate: has_write_structure,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.smart_categories.delete",
        gate: has_write_structure,
        gesture: GestureRule::Required,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.statuses.list",
        gate: has_read_games,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.games"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.statuses.create",
        gate: has_write_structure,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.structure"),
        target: OpTarget::Library,
    },
    // Sessions & Achievements
    OpSpec {
        method: "host.sessions.list",
        gate: has_read_sessions,
        gesture: GestureRule::None,
        optional_perm: Some("library.read.activity"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.sessions.add",
        gate: has_write_sessions,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.playtime"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.sessions.add_batch",
        gate: has_write_sessions,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.playtime"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.achievements.list",
        gate: has_read_achievements,
        gesture: GestureRule::None,
        optional_perm: Some("achievements_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.achievements.get_set",
        gate: has_read_achievements,
        gesture: GestureRule::None,
        optional_perm: Some("achievements_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.achievements.import",
        gate: has_write_achievements,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.achievements"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.achievements.set_set",
        gate: has_write_achievements,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.achievements"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.achievements.update_live",
        gate: has_write_unlocks,
        gesture: GestureRule::None,
        optional_perm: Some("library.write.unlocks"),
        target: OpTarget::Library,
    },
    // Launch & Downloads
    OpSpec {
        method: "host.launch.running",
        gate: has_observe_launch,
        gesture: GestureRule::None,
        optional_perm: Some("launch.observe"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.launch.start",
        gate: has_control_launch,
        gesture: GestureRule::Required,
        optional_perm: Some("launch.control"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.launch.stop",
        gate: has_control_launch,
        gesture: GestureRule::Required,
        optional_perm: Some("launch.control"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.launch.install",
        gate: has_control_launch,
        gesture: GestureRule::Required,
        optional_perm: Some("launch.control"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.launch.uninstall",
        gate: has_control_launch,
        gesture: GestureRule::Required,
        optional_perm: Some("launch.control"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.downloads.list",
        gate: has_read_downloads,
        gesture: GestureRule::None,
        optional_perm: Some("downloads_read"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.downloads.pause",
        gate: has_control_downloads,
        gesture: GestureRule::None,
        optional_perm: Some("downloads_control"),
        target: OpTarget::Library,
    },
    OpSpec {
        method: "host.downloads.resume",
        gate: has_control_downloads,
        gesture: GestureRule::None,
        optional_perm: Some("downloads_control"),
        target: OpTarget::Library,
    },
];

pub(crate) fn lookup(method: &str) -> Option<&'static OpSpec> {
    OPS_SPEC.iter().find(|spec| spec.method == method)
}
