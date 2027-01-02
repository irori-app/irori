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
    HttpLocal,
    Kv,
    StorageGame,
    Ids,
    Secrets,
    Settings,
    Fs,
    Files,
    Assets,
    Auth,
    System,
    Images,
    Emulators,
    Data,
    Library,
    Ui,
}

macro_rules! define_gates {
    ($($name:ident => ($p:pat_param, $pred:expr, $opt:expr)),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Gate { $($name,)+ }
        impl Gate {
            pub fn permits(self, perm: &ExtensionPermissions) -> bool {
                match self { $(Self::$name => { let $p = perm; $pred },)+ }
            }
            pub const fn optional_key(self) -> Option<&'static str> {
                match self { $(Self::$name => $opt,)+ }
            }
        }
    };
}

define_gates! {
    Allow => (_, true, None),
    Hosts => (p, !p.hosts.is_empty(), Some("hosts")),
    HttpLocal => (p, !p.network.local_origins_from.is_empty(), None),
    Kv => (p, p.kv, Some("kv")),
    Secrets => (p, p.secrets, Some("secrets")),
    Fs => (p, !p.fs_read_roots.is_empty(), None),
    FilePick => (p, !p.files.picks.is_empty(), None),
    FileExport => (p, p.files.export, Some("files.export")),
    AuthWeb => (p, p.auth.web_login && !p.hosts.is_empty(), None),
    AuthOAuth => (p, p.auth.oauth && !p.hosts.is_empty(), None),
    SysHw => (p, p.system_hardware, Some("system_hardware")),
    ImgPalette => (p, p.images.palette, Some("images.palette")),
    ImgRender => (p, p.images.render, Some("images.render")),
    ReadEmulators => (p, p.has_library_read(R::Emulators), Some("library.read.emulators")),
    Data => (p, !p.data.is_empty(), None),
    ExtRead => (p, !p.extensions.read.is_empty(), None),
    ReadGames => (p, p.has_library_read(R::Games), Some("library.read.games")),
    ReadPaths => (p, p.has_library_read(R::Paths), Some("library.read.paths")),
    ReadStats => (p, p.has_library_read(R::Activity) || p.has_library_read(R::Playtime), Some("library.read.activity")),
    LibUpdate => (p, p.has_library_write(W::Favourite) || p.has_library_write(W::Rating), Some("library.write.favourite")),
    WriteArt => (p, p.has_library_write(W::Art), Some("library.write.art")),
    WriteCreateLocal => (p, p.has_library_write(W::CreateLocal), Some("library.write.create_local")),
    AnyWrite => (p, !p.library_write_scopes.is_empty() || (p.has_library_read(R::Games) && (p.library_write || p.metadata_write || p.collections_write || p.sessions_write || p.achievements_write)), None),
    ReadCol => (p, p.can_read_collections(), Some("collections_read")),
    WriteCat => (p, p.has_library_write(W::Categories), Some("library.write.categories")),
    WriteStruct => (p, p.has_library_write(W::Structure), Some("library.write.structure")),
    ReadSess => (p, p.can_read_sessions(), Some("library.read.activity")),
    WriteSess => (p, p.has_library_write(W::Playtime), Some("library.write.playtime")),
    ReadAch => (p, p.can_read_achievements(), Some("achievements_read")),
    WriteAch => (p, p.has_library_write(W::Achievements), Some("library.write.achievements")),
    WriteUnlock => (p, p.has_library_write(W::Unlocks), Some("library.write.unlocks")),
    ReadDl => (p, p.can_read_downloads(), Some("downloads_read")),
    CtrlDl => (p, p.can_control_downloads(), Some("downloads_control")),
    ObsLaunch => (p, p.can_observe_launch(), Some("launch.observe")),
    CtrlLaunch => (p, p.can_control_launch(), Some("launch.control")),
    UiDesktop => (p, p.ui.desktop, Some("ui.desktop")),
    UiLayout => (p, p.ui.layout, Some("ui.layout")),
    UiNotifications => (p, p.ui.notifications, Some("ui.notifications")),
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
        let (key, now) = ((ext_id.into(), inv_id.into()), Instant::now());
        let mut map = self.active.lock();
        map.retain(|_, exp| *exp > now);
        map.insert(key.clone(), now + GESTURE_TOKEN_TTL);
        GestureGuard {
            registry: Arc::clone(self),
            key,
        }
    }
    pub fn has_valid(&self, ext_id: &str, invocation_id: Option<&str>) -> bool {
        invocation_id.is_some_and(|inv| {
            self.active
                .lock()
                .get(&(ext_id.to_owned(), inv.to_owned()))
                .is_some_and(|exp| *exp > Instant::now())
        })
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
            if let Some(s) = key.strip_prefix("library.read.")
                && let Ok(sc) = serde_json::from_value::<R>(serde_json::Value::String(s.to_owned()))
            {
                push_unique(&mut eff.library_read_scopes, sc);
            } else if let Some(s) = key.strip_prefix("library.write.")
                && let Ok(sc) = serde_json::from_value::<W>(serde_json::Value::String(s.to_owned()))
            {
                push_unique(&mut eff.library_write_scopes, sc);
            } else {
                match key.as_str() {
                    "kv" => eff.kv = true,
                    "secrets" => eff.secrets = true,
                    "collections_read" => eff.collections_read = true,
                    "achievements_read" => eff.achievements_read = true,
                    "downloads_read" => eff.downloads_read = true,
                    "downloads_control" => eff.downloads_control = true,
                    "launch.observe" => eff.launch.observe = true,
                    "launch.control" => eff.launch.control = true,
                    "files.export" => eff.files.export = true,
                    "system_hardware" => eff.system_hardware = true,
                    "images.palette" => eff.images.palette = true,
                    "images.render" => eff.images.render = true,
                    "ui.desktop" => eff.ui.desktop = true,
                    "ui.layout" => eff.ui.layout = true,
                    "ui.notifications" => eff.ui.notifications = true,
                    _ => {}
                }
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
    op!("host.http.local", HttpLocal, false, HttpLocal),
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
    op!("host.files.pick", FilePick, true, Files),
    op!("host.files.save_as", FileExport, true, Files),
    op!("host.files.read_text", FilePick, false, Files),
    op!("host.files.read_bytes", FilePick, false, Files),
    op!("host.files.read_json", FilePick, false, Files),
    op!("host.files.write_text", FilePick, false, Files),
    op!("host.files.mkdir", FilePick, false, Files),
    op!("host.files.space", FilePick, false, Files),
    op!("host.files.find_programs", FilePick, false, Files),
    op!("host.files.trash", FilePick, true, Files),
    op!("host.files.move_dir", FilePick, true, Files),
    op!("host.assets.list", Allow, false, Assets),
    op!("host.assets.read_text", Allow, false, Assets),
    op!("host.assets.read_bytes", Allow, false, Assets),
    op!("host.auth.web_login", AuthWeb, true, Auth),
    op!("host.auth.oauth", AuthOAuth, true, Auth),
    op!("host.auth.open_browser", Hosts, true, Auth),
    op!("host.system.hardware", SysHw, false, System),
    op!("host.images.palette", ImgPalette, false, Images),
    op!("host.images.render", ImgRender, false, Images),
    op!("host.emulators.list", ReadEmulators, false, Emulators),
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
    op!("host.library.set_art", WriteArt, false, Library),
    op!("host.library.add_local", WriteCreateLocal, true, Library),
    op!("host.library.find_by_path", ReadPaths, false, Library),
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
    op!("host.ui.confirm", Allow, true, Ui),
    op!("host.ui.prompt", Allow, true, Ui),
    op!("host.ui.choose", Allow, true, Ui),
    op!("host.ui.copy", Allow, true, Ui),
    op!("host.ui.notify", UiNotifications, false, Ui),
    op!("host.ui.open_surface", Allow, true, Ui),
    op!("host.ui.view", UiDesktop, false, Ui),
    op!("host.ui.set_view", UiDesktop, true, Ui),
    op!("host.ui.run_action", UiDesktop, true, Ui),
    op!("host.ui.navigate", UiDesktop, true, Ui),
    op!("host.ui.info", Allow, false, Ui),
    op!("host.ui.capabilities", Allow, false, Ui),
    op!("host.app.info", Allow, false, Ui),
    op!("host.app.open_metadata_editor", UiDesktop, true, Ui),
    op!("host.app.open_covers", UiDesktop, true, Ui),
    op!("host.app.open_game_settings", UiDesktop, true, Ui),
    op!("host.app.fetch_metadata", UiDesktop, true, Ui),
    op!("host.layout.set_grid_policy", UiLayout, false, Ui),
];

pub(crate) fn lookup(method: &str) -> Option<&'static OpSpec> {
    OPS_SPEC.iter().find(|spec| spec.method == method)
}

pub(super) fn exec_blocking_io(
    kv: &super::KvStore,
    s: &super::SecretsStore,
    fs: &super::ConfinedFsCapability,
    wk: &crate::ext_host::WorkerKey,
    granted: &[String],
    method: &str,
    p: &serde_json::Value,
) -> std::result::Result<serde_json::Value, irori_helper_ipc::content_length_rpc::RpcError> {
    use serde_json::{Value, json};
    let cap = super::cap_err;
    let game = || {
        p.get("game")
            .or_else(|| p.get("game_key"))
            .or_else(|| p.get("key"))
            .and_then(Value::as_str)
            .ok_or_else(|| super::rpc_err(super::ERR_INVALID_PARAMS, "missing 'game' parameter"))
    };
    let (k, v, pfx) = (
        || super::req_str_param(p, "key"),
        || super::req_str_param(p, "value"),
        || p.get("prefix").and_then(Value::as_str),
    );
    let path = |f: &str| super::req_str_param(p, f).map(std::path::PathBuf::from);
    let ser = |r: serde_json::Result<Value>| {
        r.map_err(|e| super::rpc_err(super::ERR_CAPABILITY_FAILED, format!("serialize: {e}")))
    };
    match method {
        "host.kv.get" => Ok(json!({ "value": kv.get(wk, &k()?).map_err(cap)? })),
        "host.kv.set" => {
            kv.set(wk, &k()?, &v()?).map_err(cap)?;
            Ok(json!({ "ok": true }))
        }
        "host.kv.delete" => Ok(json!({ "deleted": kv.delete(wk, &k()?).map_err(cap)? })),
        "host.kv.list" => Ok(json!({ "keys": kv.list(wk, pfx()).map_err(cap)? })),
        "host.storage.game.get" => {
            Ok(json!({ "value": kv.game_get(wk, game()?, &k()?).map_err(cap)? }))
        }
        "host.storage.game.set" => {
            kv.game_set(wk, game()?, &k()?, &v()?).map_err(cap)?;
            Ok(json!({ "ok": true }))
        }
        "host.storage.game.delete" => {
            Ok(json!({ "deleted": kv.game_delete(wk, game()?, &k()?).map_err(cap)? }))
        }
        "host.storage.game.list" => {
            Ok(json!({ "keys": kv.game_list(wk, game()?, pfx()).map_err(cap)? }))
        }
        "host.ids.get" => Ok(json!({ "id": kv.id_get(wk, game()?).map_err(cap)? })),
        "host.ids.set" => {
            kv.id_set(wk, game()?, &super::req_str_param(p, "id")?)
                .map_err(cap)?;
            Ok(json!({ "ok": true }))
        }
        "host.ids.delete" => Ok(json!({ "deleted": kv.id_delete(wk, game()?).map_err(cap)? })),
        "host.ids.find" => {
            Ok(json!({ "games": kv.id_find(wk, &super::req_str_param(p, "id")?).map_err(cap)? }))
        }
        "host.ids.list" => Ok(
            json!({ "ids": kv.id_list(wk).map_err(cap)?.into_iter().collect::<BTreeMap<_, _>>() }),
        ),
        "host.secrets.get" => Ok(json!({ "value": s.get(wk, &k()?).map_err(cap)? })),
        "host.secrets.set" => {
            s.set(wk, &k()?, &v()?).map_err(cap)?;
            Ok(json!({ "ok": true }))
        }
        "host.secrets.delete" => Ok(json!({ "deleted": s.delete(wk, &k()?).map_err(cap)? })),
        "host.secrets.list" => Ok(json!({ "keys": s.list_keys(wk).map_err(cap)? })),
        "host.secrets.has" => Ok(json!({ "has": s.has(wk, &k()?).map_err(cap)? })),
        "host.fs.read" => ser(serde_json::to_value(
            fs.read_file(
                granted,
                &path("root")?,
                &path("path")?,
                p.get("encoding").and_then(Value::as_str),
            )
            .map_err(cap)?,
        )),
        "host.fs.list" => Ok(
            json!({ "entries": fs.list_dir(granted, &path("root")?, &std::path::PathBuf::from(p.get("path").and_then(Value::as_str).unwrap_or(""))).map_err(cap)? }),
        ),
        "host.fs.stat" => ser(serde_json::to_value(
            fs.stat(granted, &path("root")?, &path("path")?)
                .map_err(cap)?,
        )),
        _ => Err(super::rpc_err(
            super::ERR_METHOD_NOT_FOUND,
            "unknown blocking method",
        )),
    }
}
