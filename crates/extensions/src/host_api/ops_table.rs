//! Single non-generic table-driven reverse-RPC operation specification,
//! per-invocation `GestureToken` gate (120 s TTL), and on-demand
//! `optional_permissions` prompt hook + effective permission merging.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use irori_addon_options::{ExtensionPermissions, LibraryReadScope as R, LibraryWriteScope as W};
use parking_lot::Mutex;

pub const GESTURE_TOKEN_TTL: Duration = Duration::from_secs(120);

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

#[derive(Clone, Copy)]
pub(crate) enum Gate {
    Allow,
    Hosts,
    Kv,
    Secrets,
    Fs,
    Data,
    ExtRead,
    ReadGames,
    ReadStats,
    LibUpdate,
    AnyWrite,
    ReadCol,
    WriteCat,
    WriteStruct,
    ReadSess,
    WriteSess,
    ReadAch,
    WriteAch,
    WriteUnlock,
    ReadDl,
    CtrlDl,
    ObsLaunch,
    CtrlLaunch,
}

impl Gate {
    pub fn permits(self, p: &ExtensionPermissions) -> bool {
        match self {
            Self::Allow => true,
            Self::Hosts => !p.hosts.is_empty(),
            Self::Kv => p.kv,
            Self::Secrets => p.secrets,
            Self::Fs => !p.fs_read_roots.is_empty(),
            Self::Data => !p.data.is_empty(),
            Self::ExtRead => !p.extensions.read.is_empty(),
            Self::ReadGames => p.has_library_read(R::Games),
            Self::ReadStats => p.has_library_read(R::Activity) || p.has_library_read(R::Playtime),
            Self::LibUpdate => p.has_library_write(W::Favourite) || p.has_library_write(W::Rating),
            Self::AnyWrite => {
                !p.library_write_scopes.is_empty()
                    || (p.has_library_read(R::Games)
                        && (p.library_write
                            || p.metadata_write
                            || p.collections_write
                            || p.sessions_write
                            || p.achievements_write))
            }
            Self::ReadCol => p.can_read_collections(),
            Self::WriteCat => p.has_library_write(W::Categories),
            Self::WriteStruct => p.has_library_write(W::Structure),
            Self::ReadSess => p.can_read_sessions(),
            Self::WriteSess => p.has_library_write(W::Playtime),
            Self::ReadAch => p.can_read_achievements(),
            Self::WriteAch => p.has_library_write(W::Achievements),
            Self::WriteUnlock => p.has_library_write(W::Unlocks),
            Self::ReadDl => p.can_read_downloads(),
            Self::CtrlDl => p.can_control_downloads(),
            Self::ObsLaunch => p.can_observe_launch(),
            Self::CtrlLaunch => p.can_control_launch(),
        }
    }

    pub const fn optional_key(self) -> Option<&'static str> {
        match self {
            Self::Hosts => Some("hosts"),
            Self::Kv => Some("kv"),
            Self::Secrets => Some("secrets"),
            Self::ReadGames => Some("library.read.games"),
            Self::ReadStats | Self::ReadSess => Some("library.read.activity"),
            Self::LibUpdate => Some("library.write.favourite"),
            Self::ReadCol => Some("collections_read"),
            Self::WriteCat => Some("library.write.categories"),
            Self::WriteStruct => Some("library.write.structure"),
            Self::WriteSess => Some("library.write.playtime"),
            Self::ReadAch => Some("achievements_read"),
            Self::WriteAch => Some("library.write.achievements"),
            Self::WriteUnlock => Some("library.write.unlocks"),
            Self::ReadDl => Some("downloads_read"),
            Self::CtrlDl => Some("downloads_control"),
            Self::ObsLaunch => Some("launch.observe"),
            Self::CtrlLaunch => Some("launch.control"),
            Self::Allow | Self::Fs | Self::Data | Self::ExtRead | Self::AnyWrite => None,
        }
    }
}

pub(crate) struct OpSpec {
    pub method: &'static str,
    pub gate: Gate,
    pub gesture: bool,
    pub target: OpTarget,
}

#[derive(Default)]
pub(crate) struct GestureRegistry {
    active: Mutex<BTreeMap<(String, String), Instant>>,
}

impl GestureRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn grant(
        self: &Arc<Self>,
        ext_id: impl Into<String>,
        inv_id: impl Into<String>,
    ) -> GestureGuard {
        let key = (ext_id.into(), inv_id.into());
        let now = Instant::now();
        let mut map = self.active.lock();
        map.retain(|_, exp| *exp > now);
        map.insert(key.clone(), now + GESTURE_TOKEN_TTL);
        GestureGuard {
            registry: Arc::clone(self),
            key,
        }
    }

    pub fn has_valid(&self, ext_id: &str, invocation_id: Option<&str>) -> bool {
        let Some(inv) = invocation_id else {
            return false;
        };
        self.active
            .lock()
            .get(&(ext_id.to_owned(), inv.to_owned()))
            .is_some_and(|exp| *exp > Instant::now())
    }

    pub fn revoke_ext(&self, ext_id: &str) {
        self.active.lock().retain(|(ext, _), _| ext != ext_id);
    }
}

pub(crate) struct GestureGuard {
    registry: Arc<GestureRegistry>,
    key: (String, String),
}

impl Drop for GestureGuard {
    fn drop(&mut self) {
        self.registry.active.lock().remove(&self.key);
    }
}

pub type OptionalPermissionPrompt =
    Arc<dyn Fn(String, String) -> BoxFuture<'static, bool> + Send + Sync>;

#[derive(Default)]
pub(crate) struct OptionalGrants {
    granted: Mutex<BTreeMap<String, BTreeSet<String>>>,
}

fn push_unique<T: PartialEq>(v: &mut Vec<T>, item: T) {
    if !v.contains(&item) {
        v.push(item);
    }
}

impl OptionalGrants {
    pub fn is_granted(&self, ext_id: &str, perm_key: &str) -> bool {
        self.granted
            .lock()
            .get(ext_id)
            .is_some_and(|set| set.contains(perm_key))
    }

    pub fn record(&self, ext_id: &str, perm_key: &str) {
        self.granted
            .lock()
            .entry(ext_id.to_owned())
            .or_default()
            .insert(perm_key.to_owned());
    }

    pub fn clear_ext(&self, ext_id: &str) {
        self.granted.lock().remove(ext_id);
    }

    pub fn apply_to(&self, ext_id: &str, base: &ExtensionPermissions) -> ExtensionPermissions {
        let guard = self.granted.lock();
        let Some(keys) = guard.get(ext_id) else {
            return base.clone();
        };
        let mut eff = base.clone();
        for key in keys {
            match key.as_str() {
                "kv" => eff.kv = true,
                "secrets" => eff.secrets = true,
                "collections_read" => eff.collections_read = true,
                "achievements_read" => eff.achievements_read = true,
                "downloads_read" => eff.downloads_read = true,
                "downloads_control" => eff.downloads_control = true,
                "launch.observe" => eff.launch.observe = true,
                "launch.control" => eff.launch.control = true,
                "library.read.games" => push_unique(&mut eff.library_read_scopes, R::Games),
                "library.read.playtime" => push_unique(&mut eff.library_read_scopes, R::Playtime),
                "library.read.activity" => push_unique(&mut eff.library_read_scopes, R::Activity),
                "library.read.art" => push_unique(&mut eff.library_read_scopes, R::Art),
                "library.read.notes" => push_unique(&mut eff.library_read_scopes, R::Notes),
                "library.read.paths" => push_unique(&mut eff.library_read_scopes, R::Paths),
                "library.read.hidden" => push_unique(&mut eff.library_read_scopes, R::Hidden),
                "library.write.status" => push_unique(&mut eff.library_write_scopes, W::Status),
                "library.write.categories" => {
                    push_unique(&mut eff.library_write_scopes, W::Categories);
                }
                "library.write.structure" => {
                    push_unique(&mut eff.library_write_scopes, W::Structure);
                }
                "library.write.metadata" => push_unique(&mut eff.library_write_scopes, W::Metadata),
                "library.write.favourite" => {
                    push_unique(&mut eff.library_write_scopes, W::Favourite);
                }
                "library.write.rating" => push_unique(&mut eff.library_write_scopes, W::Rating),
                "library.write.notes" => push_unique(&mut eff.library_write_scopes, W::Notes),
                "library.write.achievements" => {
                    push_unique(&mut eff.library_write_scopes, W::Achievements);
                }
                "library.write.unlocks" => push_unique(&mut eff.library_write_scopes, W::Unlocks),
                "library.write.playtime" => push_unique(&mut eff.library_write_scopes, W::Playtime),
                "library.write.hidden" => push_unique(&mut eff.library_write_scopes, W::Hidden),
                _ => {}
            }
        }
        eff
    }
}

macro_rules! op {
    ($m:literal, $g:ident, $gest:literal, $t:ident) => {
        OpSpec {
            method: $m,
            gate: Gate::$g,
            gesture: $gest,
            target: OpTarget::$t,
        }
    };
}

pub(crate) const OPS_SPEC: &[OpSpec] = &[
    op!("host.ping", Allow, false, Ping),
    op!("host.http.fetch", Hosts, false, HttpFetch),
    op!("net.fetch", Hosts, false, HttpFetch),
    op!("host.kv.get", Kv, false, Kv),
    op!("host.kv.set", Kv, false, Kv),
    op!("host.kv.delete", Kv, false, Kv),
    op!("host.kv.list", Kv, false, Kv),
    op!("host.storage.game.get", Kv, false, StorageGame),
    op!("host.storage.game.set", Kv, false, StorageGame),
    op!("host.storage.game.delete", Kv, false, StorageGame),
    op!("host.storage.game.list", Kv, false, StorageGame),
    op!("host.ids.get", Kv, false, Ids),
    op!("host.ids.set", Kv, false, Ids),
    op!("host.ids.delete", Kv, false, Ids),
    op!("host.ids.find", Kv, false, Ids),
    op!("host.ids.list", Kv, false, Ids),
    op!("host.secrets.get", Secrets, false, Secrets),
    op!("host.secrets.set", Secrets, false, Secrets),
    op!("host.secrets.delete", Secrets, false, Secrets),
    op!("host.secrets.list", Secrets, false, Secrets),
    op!("host.secrets.has", Secrets, false, Secrets),
    op!("host.settings.get", Allow, false, Settings),
    op!("host.settings.all", Allow, false, Settings),
    op!("host.settings.get_secret", Secrets, false, Settings),
    op!("host.fs.read", Fs, false, Fs),
    op!("host.fs.list", Fs, false, Fs),
    op!("host.fs.stat", Fs, false, Fs),
    op!("host.data.set", Data, false, Data),
    op!("host.data.set_game", Data, false, Data),
    op!("host.data.set_many", Data, false, Data),
    op!("host.data.publish_list", Data, false, Data),
    op!("host.data.read", ExtRead, false, Data),
    op!("host.library.list", ReadGames, false, Library),
    op!("host.library.query", ReadGames, false, Library),
    op!("host.library.get", ReadGames, false, Library),
    op!("host.library.selected", ReadGames, false, Library),
    op!("host.library.stats_period", ReadStats, false, Library),
    op!("host.library.update", LibUpdate, false, Library),
    op!("host.library.apply_batch", AnyWrite, false, Library),
    op!("host.library.undo", AnyWrite, false, Library),
    op!("host.library.undo_list", ReadGames, false, Library),
    op!("host.collections.list", ReadCol, false, Library),
    op!("host.collections.update", WriteCat, false, Library),
    op!("host.categories.list", ReadCol, false, Library),
    op!("host.categories.update", WriteCat, false, Library),
    op!("host.categories.create", WriteStruct, false, Library),
    op!("host.categories.rename", WriteStruct, true, Library),
    op!("host.categories.delete", WriteStruct, true, Library),
    op!("host.smart_categories.list", ReadCol, false, Library),
    op!("host.smart_categories.create", WriteStruct, false, Library),
    op!("host.smart_categories.delete", WriteStruct, true, Library),
    op!("host.statuses.list", ReadGames, false, Library),
    op!("host.statuses.create", WriteStruct, false, Library),
    op!("host.sessions.list", ReadSess, false, Library),
    op!("host.sessions.add", WriteSess, false, Library),
    op!("host.sessions.add_batch", WriteSess, false, Library),
    op!("host.achievements.list", ReadAch, false, Library),
    op!("host.achievements.get_set", ReadAch, false, Library),
    op!("host.achievements.import", WriteAch, false, Library),
    op!("host.achievements.set_set", WriteAch, false, Library),
    op!("host.achievements.update_live", WriteUnlock, false, Library),
    op!("host.launch.running", ObsLaunch, false, Library),
    op!("host.launch.start", CtrlLaunch, true, Library),
    op!("host.launch.stop", CtrlLaunch, true, Library),
    op!("host.launch.install", CtrlLaunch, true, Library),
    op!("host.launch.uninstall", CtrlLaunch, true, Library),
    op!("host.downloads.list", ReadDl, false, Library),
    op!("host.downloads.pause", CtrlDl, false, Library),
    op!("host.downloads.resume", CtrlDl, false, Library),
];

pub(crate) fn lookup(method: &str) -> Option<&'static OpSpec> {
    OPS_SPEC.iter().find(|spec| spec.method == method)
}
