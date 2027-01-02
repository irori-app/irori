//! Typed extension registry and lifecycle hook traits decoupling `irori-services`.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{CancellationToken, GameId, GameInfo, async_trait, install::ProgressSink};
use irori_core_io::github_releases::CheckKind;
use irori_runtime::mangohud::MangoState;
use irori_settings_schema::{
    AppSettings, GameSettings, GameSettingsOverrides, MangoHudProfile, OptiscalerDefaults,
    RtssLimiterOptions,
};
use parking_lot::RwLock;

use crate::Backend;
use crate::steam_launch_compose::SteamGameLaunchExtras;
use crate::updates::ComponentKind;

#[derive(Debug, Clone)]
pub struct ExtraComponentUpdate {
    pub id: String,
    pub kind: ComponentKind,
    pub name: String,
    pub installed: String,
    pub latest: String,
    pub notes_url: Option<String>,
}

#[async_trait]
pub trait SessionHandle: Send + Sync {
    async fn stop(self: Box<Self>);
}

#[async_trait]
pub trait LaunchHook: Send + Sync {
    async fn before_prepare(&self, _backend: &Backend, _id: &GameId) {}
    async fn apply_wine_env(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: &GameInfo,
        _env: &mut BTreeMap<String, String>,
    ) {
    }
    async fn steam_launch_extras(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: Option<&GameInfo>,
        _extras: &mut SteamGameLaunchExtras,
    ) {
    }
    async fn before_spawn(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _title: &str,
        _app: &AppSettings,
        _settings: &GameSettings,
        _sandboxed: bool,
    ) {
    }
    fn take_launch_veto(&self, _id: &GameId) -> Option<(String, String)> {
        None
    }
    async fn on_spawn_failed(&self, _backend: &Backend, _id: &GameId) {}
    fn on_session_pid(&self, _backend: &Backend, _id: &GameId, _pid: u32) {}
    fn on_session_started(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: &GameInfo,
        _settings: &GameSettings,
        _pid: u32,
        _sound_app: Option<String>,
    ) -> Option<Box<dyn SessionHandle>> {
        None
    }
    async fn on_session_ending(&self, _backend: &Backend, _id: &GameId) {}
    fn lock_playtime(&self) -> Option<Box<dyn Any + Send>> {
        None
    }
    async fn on_session_finished(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _title: &str,
        _settings: &GameSettings,
        _mods_deployed: bool,
    ) {
    }
    async fn deploy_before_launch(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: &GameInfo,
        _log_file: &Path,
    ) -> Result<bool> {
        Ok(false)
    }
    async fn restore_after_launch(&self, _backend: &Backend, _id: &GameId, _title: &str) {}
    fn on_shutdown(&self, _backend: &Backend) {}
}

#[async_trait]
pub trait PeriodicTask: Send + Sync {
    async fn run_periodic(&self, backend: &Backend);
}

#[async_trait]
pub trait KeyringUnlockHook: Send + Sync {
    async fn on_keyring_unlock(&self, backend: &Backend);
}

#[async_trait]
pub trait TuningSyncHook: Send + Sync {
    async fn sync_installed_optiscaler_defaults(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _opti: &OptiscalerDefaults,
        _fsr4_upgrade: bool,
    ) -> Result<bool> {
        Ok(false)
    }
    fn apply_rtss_limiter(
        &self,
        _backend: &Backend,
        _scope_game: Option<&GameId>,
        _limiter: &RtssLimiterOptions,
    ) {
    }
    fn rtss_session_state(&self, _backend: &Backend, _id: &GameId) -> Option<MangoState> {
        None
    }
    async fn rtss_set_session_state(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _state: MangoState,
    ) -> Option<Result<MangoState>> {
        None
    }
    async fn rtss_sync_global_live(
        &self,
        _backend: &Backend,
        _app: &AppSettings,
        _fps_limit_update: Option<Option<u32>>,
        _no_display_update: Option<bool>,
    ) -> Result<()> {
        Ok(())
    }
    async fn rtss_sync_game_live(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _profile: &MangoHudProfile,
        _fps_limit_update: Option<Option<u32>>,
        _no_display_update: Option<bool>,
    ) -> Result<()> {
        Ok(())
    }
    async fn sync_steam_user_reg(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _add: &[String],
        _remove: &[String],
    ) {
    }
    async fn check_extra_component_updates(
        &self,
        _backend: &Backend,
        _check: CheckKind,
    ) -> (Vec<ExtraComponentUpdate>, Vec<anyhow::Error>) {
        (Vec::new(), Vec::new())
    }
    async fn apply_extra_component_update(
        &self,
        _backend: &Backend,
        _id: &str,
        _progress: ProgressSink,
        _cancel: CancellationToken,
    ) -> Result<bool> {
        Ok(false)
    }
}

type JsonMap = serde_json::Map<String, serde_json::Value>;
type Ov = GameSettingsOverrides;
pub type PrefixResolveFn = Arc<dyn Fn(&AppSettings, &GameId, &Ov) -> Option<Ov> + Send + Sync>;
pub type PrefixExportMetaFn = Arc<dyn Fn(&Path) -> Option<(String, JsonMap)> + Send + Sync>;
pub type PrefixImportMetaFn = Arc<dyn Fn(&Path, Option<&str>, &JsonMap) + Send + Sync>;
pub type PrefixGameKeysFn =
    Arc<dyn Fn(&Backend) -> Arc<HashMap<GameId, Vec<String>>> + Send + Sync>;
pub type PrefixChoiceNameFn = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

pub struct PrefixHooks {
    pub resolve_settings: PrefixResolveFn,
    pub is_managed: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
    pub choice_name: PrefixChoiceNameFn,
    pub export_meta: PrefixExportMetaFn,
    pub import_meta: PrefixImportMetaFn,
    pub export_store: Arc<dyn Fn() -> Option<serde_json::Value> + Send + Sync>,
    pub import_store: Arc<dyn Fn(&serde_json::Value) -> usize + Send + Sync>,
    pub game_prefixes: PrefixGameKeysFn,
}

pub struct SaveSnapshotHookRef(pub Arc<dyn SaveSnapshotHook>);

#[async_trait]
pub trait SaveSnapshotHook: Send + Sync {
    async fn take_snapshot(&self, backend: &Backend, id: &GameId, saves: &str, reason: &str);
    async fn before_prefix_tool(
        &self,
        _backend: &Backend,
        _prefix: &Path,
        _tool: &str,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct ExtensionHost {
    extensions: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    launch_hooks: RwLock<Vec<Arc<dyn LaunchHook>>>,
    periodic_tasks: RwLock<Vec<Arc<dyn PeriodicTask>>>,
    keyring_hooks: RwLock<Vec<Arc<dyn KeyringUnlockHook>>>,
    tuning_hooks: RwLock<Vec<Arc<dyn TuningSyncHook>>>,
    save_snapshot_hook: RwLock<Option<Arc<dyn SaveSnapshotHook>>>,
}

impl ExtensionHost {
    pub(crate) fn register_extension<T: Send + Sync + 'static>(&self, ext: Arc<T>) {
        self.extensions.write().insert(TypeId::of::<T>(), ext);
    }
    pub(crate) fn extension<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.extensions
            .read()
            .get(&TypeId::of::<T>())
            .cloned()
            .and_then(|any| any.downcast::<T>().ok())
    }
    fn get_or_init_extension<T: Send + Sync + 'static>(&self, init: impl FnOnce() -> T) -> Arc<T> {
        if let Some(existing) = self.extension::<T>() {
            return existing;
        }
        let mut map = self.extensions.write();
        if let Some(existing) = map
            .get(&TypeId::of::<T>())
            .cloned()
            .and_then(|any| any.downcast::<T>().ok())
        {
            return existing;
        }
        let created = Arc::new(init());
        map.insert(TypeId::of::<T>(), created.clone());
        created
    }
    fn register_launch_hook(&self, hook: Arc<dyn LaunchHook>) {
        self.launch_hooks.write().push(hook);
    }
    pub(crate) fn launch_hooks(&self) -> Vec<Arc<dyn LaunchHook>> {
        self.launch_hooks.read().clone()
    }
    fn register_periodic_task(&self, task: Arc<dyn PeriodicTask>) {
        self.periodic_tasks.write().push(task);
    }
    pub(crate) fn periodic_tasks(&self) -> Vec<Arc<dyn PeriodicTask>> {
        self.periodic_tasks.read().clone()
    }
    fn register_keyring_unlock_hook(&self, hook: Arc<dyn KeyringUnlockHook>) {
        self.keyring_hooks.write().push(hook);
    }
    pub(crate) fn keyring_unlock_hooks(&self) -> Vec<Arc<dyn KeyringUnlockHook>> {
        self.keyring_hooks.read().clone()
    }
    fn register_tuning_sync_hook(&self, hook: Arc<dyn TuningSyncHook>) {
        self.tuning_hooks.write().push(hook);
    }
    fn tuning_sync_hooks(&self) -> Vec<Arc<dyn TuningSyncHook>> {
        self.tuning_hooks.read().clone()
    }
    fn register_save_snapshot_hook(&self, hook: Arc<dyn SaveSnapshotHook>) {
        *self.save_snapshot_hook.write() = Some(hook);
    }
    pub(crate) fn save_snapshot_hook(&self) -> Option<Arc<dyn SaveSnapshotHook>> {
        self.save_snapshot_hook.read().clone()
    }
}

impl Backend {
    pub fn register_extension<T: Send + Sync + 'static>(&self, ext: Arc<T>) {
        self.extensions.register_extension(ext);
    }
    pub fn extension<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.extensions.extension()
    }
    pub fn get_or_init_extension<T: Send + Sync + 'static>(
        &self,
        init: impl FnOnce() -> T,
    ) -> Arc<T> {
        self.extensions.get_or_init_extension(init)
    }
    pub fn register_launch_hook(&self, hook: Arc<dyn LaunchHook>) {
        self.extensions.register_launch_hook(hook);
    }
    pub fn register_periodic_task(&self, task: Arc<dyn PeriodicTask>) {
        self.extensions.register_periodic_task(task);
    }
    pub fn register_keyring_unlock_hook(&self, hook: Arc<dyn KeyringUnlockHook>) {
        self.extensions.register_keyring_unlock_hook(hook);
    }
    pub fn register_tuning_sync_hook(&self, hook: Arc<dyn TuningSyncHook>) {
        self.extensions.register_tuning_sync_hook(hook);
    }
    pub fn register_save_snapshot_hook(&self, hook: Arc<dyn SaveSnapshotHook>) {
        self.extensions
            .register_extension(Arc::new(SaveSnapshotHookRef(hook.clone())));
        self.extensions.register_save_snapshot_hook(hook);
    }
    pub async fn sync_installed_optiscaler_defaults_hook(
        &self,
        id: &GameId,
        opti: &OptiscalerDefaults,
        fsr4_upgrade: bool,
    ) -> Result<bool> {
        let mut synced = false;
        for hook in self.extensions.tuning_sync_hooks() {
            if hook
                .sync_installed_optiscaler_defaults(self, id, opti, fsr4_upgrade)
                .await?
            {
                synced = true;
            }
        }
        Ok(synced)
    }
    pub fn apply_rtss_limiter_hook(
        &self,
        scope_game: Option<&GameId>,
        limiter: &RtssLimiterOptions,
    ) {
        for hook in self.extensions.tuning_sync_hooks() {
            hook.apply_rtss_limiter(self, scope_game, limiter);
        }
    }
    pub(crate) fn rtss_session_state_hook(&self, id: &GameId) -> Option<MangoState> {
        self.extensions
            .tuning_sync_hooks()
            .into_iter()
            .find_map(|h| h.rtss_session_state(self, id))
    }
    pub(crate) async fn rtss_set_session_state_hook(
        &self,
        id: &GameId,
        state: MangoState,
    ) -> Option<Result<MangoState>> {
        for hook in self.extensions.tuning_sync_hooks() {
            if let Some(res) = hook.rtss_set_session_state(self, id, state).await {
                return Some(res);
            }
        }
        None
    }
    pub(crate) async fn rtss_sync_global_live_hook(
        &self,
        app: &AppSettings,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        for hook in self.extensions.tuning_sync_hooks() {
            hook.rtss_sync_global_live(self, app, fps_limit_update, no_display_update)
                .await?;
        }
        Ok(())
    }
    pub(crate) async fn rtss_sync_game_live_hook(
        &self,
        id: &GameId,
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        for hook in self.extensions.tuning_sync_hooks() {
            hook.rtss_sync_game_live(self, id, profile, fps_limit_update, no_display_update)
                .await?;
        }
        Ok(())
    }
    pub async fn sync_steam_user_reg_hook(&self, id: &GameId, add: &[String], remove: &[String]) {
        for hook in self.extensions.tuning_sync_hooks() {
            hook.sync_steam_user_reg(self, id, add, remove).await;
        }
    }
    pub(crate) async fn check_extra_component_updates_hook(
        &self,
        check: CheckKind,
    ) -> (Vec<ExtraComponentUpdate>, Vec<anyhow::Error>) {
        let (mut updates, mut errors) = (Vec::new(), Vec::new());
        for hook in self.extensions.tuning_sync_hooks() {
            let (u, e) = hook.check_extra_component_updates(self, check).await;
            updates.extend(u);
            errors.extend(e);
        }
        (updates, errors)
    }
    pub(crate) async fn apply_extra_component_update_hook(
        &self,
        id: &str,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        for hook in self.extensions.tuning_sync_hooks() {
            if hook
                .apply_extra_component_update(self, id, progress.clone(), cancel.clone())
                .await?
            {
                return Ok(());
            }
        }
        anyhow::bail!("No registered handler for component update {id}")
    }
    pub(crate) async fn before_prefix_tool_hook(
        &self,
        prefix: &Path,
        tool: &str,
    ) -> anyhow::Result<()> {
        if let Some(hook) = self.extensions.save_snapshot_hook() {
            hook.before_prefix_tool(self, prefix, tool).await?;
        } else if self.settings.app().backups.prefix_snapshots_before_tools {
            anyhow::bail!("Prefix snapshots unavailable");
        }
        Ok(())
    }
    pub(crate) fn lock_playtime_guards(&self) -> Vec<Box<dyn Any + Send>> {
        self.extensions
            .launch_hooks()
            .into_iter()
            .filter_map(|h| h.lock_playtime())
            .collect()
    }
    pub async fn apply_wine_env_hooks(
        &self,
        id: &GameId,
        game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        for hook in self.extensions.launch_hooks() {
            hook.apply_wine_env(self, id, game, env).await;
        }
    }
    pub fn is_isolated(&self) -> bool {
        self.isolated
    }
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }
    pub async fn wait_until_sessions_adopted(&self) {
        let mut rx = self.sessions_adopted_tx.subscribe();
        if *rx.borrow() {
            return;
        }
        if rx.wait_for(|&done| done).await.is_err() {
            tracing::debug!("sessions_adopted watch channel closed");
        }
    }
}
