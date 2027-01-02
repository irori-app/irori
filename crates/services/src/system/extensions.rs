//! Typed extension registry and lifecycle hook traits decoupling
//! `irori-services` Core from the four optional service satellites
//! (`irori-services-mods`, `irori-services-discover`, `irori-services-backups`,
//! `irori-services-media-tuning`).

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

/// Component update discovered by a service satellite (frame-gen layers, ANR FG).
#[derive(Debug, Clone)]
pub struct ExtraComponentUpdate {
    pub id: String,
    pub kind: ComponentKind,
    pub name: String,
    pub installed: String,
    pub latest: String,
    pub notes_url: Option<String>,
}

/// Active per-session background guard (replay recorder, periodic Ludusavi
/// backup task) stopped cleanly when the game session ends.
#[async_trait]
pub trait SessionHandle: Send + Sync {
    async fn stop(self: Box<Self>);
}

/// Lifecycle hook registered by a service satellite to participate in game
/// launches, Steam launch option composition, interactive startup, and shutdown.
#[async_trait]
pub trait LaunchHook: Send + Sync {
    /// Restore or prepare per-game files (e.g. graphics mods) before spawning.
    async fn before_prepare(&self, _backend: &Backend, _id: &GameId) {}

    /// Apply Wine/Proton environment overrides before spawning.
    async fn apply_wine_env(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: &GameInfo,
        _env: &mut BTreeMap<String, String>,
    ) {
    }

    /// Populate Steam Launch Options extras (DLL overrides and OptiScaler env).
    async fn steam_launch_extras(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: Option<&GameInfo>,
        _extras: &mut SteamGameLaunchExtras,
    ) {
    }

    /// Called just before spawning the game process (e.g. RTSS session prep).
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

    /// Return any authorized pre-launch veto `(ext_id, reason)` recorded during
    /// `apply_wine_env` or `before_spawn` so launch aborts cleanly before spawn.
    fn take_launch_veto(&self, _id: &GameId) -> Option<(String, String)> {
        None
    }

    /// Called if spawning the game process fails (e.g. RTSS cleanup).
    async fn on_spawn_failed(&self, _backend: &Backend, _id: &GameId) {}

    /// Called immediately after registering the spawned PID in `running`.
    fn on_session_pid(&self, _backend: &Backend, _id: &GameId, _pid: u32) {}

    /// Called right after the game process spawns; may return a [`SessionHandle`]
    /// whose [`SessionHandle::stop`] runs before [`Self::on_session_finished`].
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

    /// Called at the start of `finish_session` before removing the running entry.
    async fn on_session_ending(&self, _backend: &Backend, _id: &GameId) {}

    /// Acquire a playtime-serialization guard while recording session/playtime
    /// updates so library sync observes atomic updates.
    fn lock_playtime(&self) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// Called when a game session finishes (after processes exit, replay /
    /// periodic backups have stopped, and cloud saves have synced; BEFORE
    /// [`Self::restore_after_launch`]).
    async fn on_session_finished(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _title: &str,
        _settings: &GameSettings,
        _mods_deployed: bool,
    ) {
    }

    /// Deploy mods before launching a game; returns `true` when mods were deployed
    /// and must be restored in [`Self::restore_after_launch`].
    async fn deploy_before_launch(
        &self,
        _backend: &Backend,
        _id: &GameId,
        _game: &GameInfo,
        _log_file: &Path,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Restore mods after a game finishes or fails to start.
    async fn restore_after_launch(&self, _backend: &Backend, _id: &GameId, _title: &str) {}

    /// Called when [`Backend::shutdown`] runs.
    fn on_shutdown(&self, _backend: &Backend) {}
}

/// Periodic background task run on the backend's interactive timer loop.
#[async_trait]
pub trait PeriodicTask: Send + Sync {
    async fn run_periodic(&self, backend: &Backend);
}

/// Hook invoked after the OS keyring unlocks so secret-backed caches can clear.
#[async_trait]
pub trait KeyringUnlockHook: Send + Sync {
    async fn on_keyring_unlock(&self, backend: &Backend);
}

/// Hook decoupling `crates/ui/src/perf/mutate.rs` and `mangohud.rs` from
/// `services-media-tuning` (`optiscaler` and `rtss`).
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

/// Zero-method hook table registered by `irori-services-prefixes` via
/// [`Backend::register_extension`] (adds zero `pub fn` items to `irori-services`).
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

/// Extension wrapper exposing the registered [`SaveSnapshotHook`] to other satellites.
pub struct SaveSnapshotHookRef(pub Arc<dyn SaveSnapshotHook>);

/// Hook decoupling `Backend::snapshot_saves` and `prefix_tools` in Core from
/// `services-backups`.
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

/// Type-erased extension state and lifecycle hooks held by [`crate::Inner`].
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
    /// Register a singleton satellite state value on this backend.
    pub fn register_extension<T: Send + Sync + 'static>(&self, ext: Arc<T>) {
        self.extensions.register_extension(ext);
    }

    /// Look up a previously registered satellite state value.
    pub fn extension<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.extensions.extension()
    }

    /// Look up or lazily initialize a satellite state value on this backend.
    pub fn get_or_init_extension<T: Send + Sync + 'static>(
        &self,
        init: impl FnOnce() -> T,
    ) -> Arc<T> {
        self.extensions.get_or_init_extension(init)
    }

    /// Register a [`LaunchHook`] implemented by a service satellite.
    pub fn register_launch_hook(&self, hook: Arc<dyn LaunchHook>) {
        self.extensions.register_launch_hook(hook);
    }

    /// Register a [`PeriodicTask`] implemented by a service satellite.
    pub fn register_periodic_task(&self, task: Arc<dyn PeriodicTask>) {
        self.extensions.register_periodic_task(task);
    }

    /// Register a [`KeyringUnlockHook`] implemented by a service satellite.
    pub fn register_keyring_unlock_hook(&self, hook: Arc<dyn KeyringUnlockHook>) {
        self.extensions.register_keyring_unlock_hook(hook);
    }

    /// Register a [`TuningSyncHook`] implemented by a service satellite.
    pub fn register_tuning_sync_hook(&self, hook: Arc<dyn TuningSyncHook>) {
        self.extensions.register_tuning_sync_hook(hook);
    }

    /// Register a [`SaveSnapshotHook`] implemented by `services-backups`.
    pub fn register_save_snapshot_hook(&self, hook: Arc<dyn SaveSnapshotHook>) {
        self.extensions
            .register_extension(Arc::new(SaveSnapshotHookRef(hook.clone())));
        self.extensions.register_save_snapshot_hook(hook);
    }

    /// Synchronize installed OptiScaler defaults via any registered
    /// [`TuningSyncHook`] (no-op returning `Ok(false)` when `services-media-tuning`
    /// is not compiled/registered).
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

    /// Apply Windows RTSS frame limiter live via any registered [`TuningSyncHook`].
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

    /// Synchronize Proton `user.reg` DLL overrides for Steam Windows games on
    /// Linux via any registered [`TuningSyncHook`].
    pub async fn sync_steam_user_reg_hook(&self, id: &GameId, add: &[String], remove: &[String]) {
        for hook in self.extensions.tuning_sync_hooks() {
            hook.sync_steam_user_reg(self, id, add, remove).await;
        }
    }

    pub(crate) async fn check_extra_component_updates_hook(
        &self,
        check: CheckKind,
    ) -> (Vec<ExtraComponentUpdate>, Vec<anyhow::Error>) {
        let mut updates = Vec::new();
        let mut errors = Vec::new();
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

    /// Acquire all registered playtime-serialization guards (e.g. library sync).
    pub(crate) fn lock_playtime_guards(&self) -> Vec<Box<dyn Any + Send>> {
        self.extensions
            .launch_hooks()
            .into_iter()
            .filter_map(|h| h.lock_playtime())
            .collect()
    }

    /// Apply Wine/Proton environment overrides from all registered launch hooks.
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

    /// Whether this backend was started for isolated offline tests.
    pub fn is_isolated(&self) -> bool {
        self.isolated
    }

    /// Whether this backend was started in interactive desktop mode.
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Wait until startup session adoption (`adopt_sessions`) has finished.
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
