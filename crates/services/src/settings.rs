//! Application settings and sparse per-game overrides, persisted as JSON.

use std::collections::HashMap;
use std::sync::Arc;

use irori_core::json_store;
use irori_core::settings::{AppSettings, FirewallMode, GameSettings, GameSettingsOverrides};
use irori_core::{Event, EventBus, GameId, HostPlatform, LaunchPreset, Paths, Runner};
use parking_lot::{Mutex, RwLock};
use serde_json::Value;

use crate::windows_sandbox::FirewallCleanupAction;

type FirewallHook = Arc<dyn Fn(FirewallCleanupAction) + Send + Sync>;
pub type WineVersionHook = Arc<dyn Fn(GameId) + Send + Sync>;

fn defaults_for_game(app: &AppSettings, runner: &Runner) -> GameSettings {
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(runner);
    defaults
}

fn sandbox_firewall_reconcile_needed(
    prev: irori_core::SandboxSettings,
    next: irori_core::SandboxSettings,
) -> bool {
    prev.no_network && (!next.no_network || prev.no_home != next.no_home)
}

fn store_no_network_disabled(prev: &AppSettings, next: &AppSettings) -> bool {
    prev.store_sandbox.iter().any(|(runner_id, prev_sb)| {
        let next_sb = next
            .store_sandbox
            .get(runner_id)
            .copied()
            .unwrap_or(next.game.sandbox);
        sandbox_firewall_reconcile_needed(*prev_sb, next_sb)
    })
}

pub struct SettingsService {
    app: RwLock<Arc<AppSettings>>,
    app_writer: Mutex<()>,
    /// Monotonic revision bumped on every `AppSettings` mutation (avoids
    /// `Arc::as_ptr` ABA reuse in downstream caches).
    pub app_settings_rev: std::sync::atomic::AtomicU64,
    /// True when neither `config.json` nor `onboarding-done` existed at load
    /// time (a brand-new install).
    fresh_install: bool,
    /// Whether these settings drive the process-wide network policy
    /// (`irori_core::net`): the app's and the command line's do; tests'
    /// backends don't, so one test working offline can't reach another.
    network_policy: std::sync::atomic::AtomicBool,
    /// Loaded lazily per game; absent key = not loaded yet.
    overrides: RwLock<HashMap<GameId, GameSettingsOverrides>>,
    /// Games confirmed to have no non-empty on-disk override file, preventing
    /// repeated `open()` syscalls while keeping `overrides` free of empty maps.
    missing_overrides: RwLock<std::collections::HashSet<GameId>>,
    /// Bumped whenever any per-game override changes so sync detects edits in O(1).
    game_settings_rev: std::sync::atomic::AtomicU64,
    firewall_reconcile: Mutex<Option<FirewallHook>>,
    wine_version_changed: Mutex<Option<WineVersionHook>>,
    extensions: Arc<crate::extensions::ExtensionHost>,
    bus: EventBus,
}

/// Scan `<config>/games/<runner>/<stem>.json` once so batch callers avoid
/// probing nonexistent per-game override files one by one.
fn existing_game_settings_files() -> HashMap<String, std::collections::HashSet<String>> {
    let mut out: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    let root = Paths::get().config.join("games");
    let Ok(runners) = std::fs::read_dir(&root) else {
        return out;
    };
    for runner_entry in runners.flatten() {
        let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
            continue;
        };
        let runner_name = runner_entry.file_name().to_string_lossy().into_owned();
        let mut stems = std::collections::HashSet::new();
        for file_entry in files.flatten() {
            let path = file_entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                stems.insert(stem.to_owned());
            }
        }
        if !stems.is_empty() {
            out.insert(runner_name, stems);
        }
    }
    out
}

/// Cap on cached negative override lookups so memory stays bounded.
const MAX_MISSING_OVERRIDES: usize = 8_192;

/// Migrate a v1.3.1 config that hid Steam via the removed `iroriUi.stores.steam`
/// flag into `iroriSteamLocal = false` when `iroriSteamLocal` is not yet set.
fn legacy_steam_was_hidden(raw: &Value) -> bool {
    raw.get("iroriSteamLocal").is_none()
        && raw
            .get("iroriUi")
            .and_then(|ui| ui.get("stores"))
            .and_then(|stores| stores.get("steam"))
            .and_then(Value::as_bool)
            == Some(false)
}

/// Migrate legacy fields in a loaded `config.json` that predate their current
/// dedicated `AppSettings` flags.
fn apply_legacy_migrations(raw: &Value, app: &mut AppSettings) {
    if legacy_steam_was_hidden(raw) {
        app.steam_local = false;
    }
    if raw.get("iroriSteamChina").is_none() {
        app.migrate_legacy_steam_china();
    }
}

impl irori_packs::PackPreferences for SettingsService {
    fn save_slots(
        &self,
        change: impl FnOnce(&mut irori_core::settings::PackSlotsPrefs),
    ) -> anyhow::Result<()> {
        use irori_packs::AppearancePreferences as _;
        self.save_appearance(|ui| {
            change(&mut ui.pack_slots);
            Ok(())
        })
    }
}

impl irori_packs::AppearancePreferences for SettingsService {
    fn save_appearance(
        &self,
        change: impl FnOnce(&mut irori_core::settings::UiPrefs) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.commit_app(
            |app| change(&mut app.ui),
            true,
            &Paths::get().settings_file(),
        )
    }
}

impl SettingsService {
    pub(crate) fn load(bus: EventBus, extensions: Arc<crate::extensions::ExtensionHost>) -> Self {
        let path = Paths::get().settings_file();
        let onboarding_done = Paths::get().state_dir().join("onboarding-done");
        let (file_exists, app) = match json_store::read::<Value>(&path) {
            Ok(Some(raw)) => {
                let mut app: AppSettings =
                    serde_json::from_value(raw.clone()).unwrap_or_else(|e| {
                        tracing::warn!("invalid JSON in {}: {e:#}; using defaults", path.display());
                        AppSettings::default()
                    });
                apply_legacy_migrations(&raw, &mut app);
                (true, app)
            }
            Ok(None) => (false, AppSettings::default()),
            Err(e) => {
                tracing::warn!("{e:#}; using defaults");
                (true, AppSettings::default())
            }
        };
        let fresh_install = !file_exists && !onboarding_done.exists();
        // Before any game's settings are read: lists written before they
        // merged with the defaults keep what they left out.
        crate::settings_migration::migrate_game_lists(
            &Paths::get().config.join("games"),
            &Paths::get().state_dir().join("migrations.json"),
            &app.game,
        );
        Self {
            fresh_install,
            network_policy: std::sync::atomic::AtomicBool::new(false),
            app_writer: Mutex::new(()),
            app: RwLock::new(Arc::new(app)),
            app_settings_rev: std::sync::atomic::AtomicU64::new(1),
            overrides: RwLock::new(HashMap::new()),
            missing_overrides: RwLock::new(std::collections::HashSet::new()),
            game_settings_rev: std::sync::atomic::AtomicU64::new(0),
            firewall_reconcile: Mutex::new(None),
            wine_version_changed: Mutex::new(None),
            extensions,
            bus,
        }
    }

    fn base_for_game(
        &self,
        app: &AppSettings,
        id: &GameId,
        o: &GameSettingsOverrides,
    ) -> GameSettings {
        let d = defaults_for_game(app, &id.runner);
        match self
            .extensions
            .extension::<crate::extensions::PrefixHooks>()
            .and_then(|h| (h.resolve_settings)(app, id, o))
        {
            Some(p) => p.apply(&d),
            None => d,
        }
    }

    pub(crate) fn set_firewall_reconcile(&self, hook: FirewallHook) {
        *self.firewall_reconcile.lock() = Some(hook);
    }

    pub fn set_wine_version_changed(&self, hook: WineVersionHook) {
        *self.wine_version_changed.lock() = Some(hook);
    }

    fn notify_wine_version_changed(&self, id: GameId) {
        let hook = self.wine_version_changed.lock().clone();
        if let Some(hook) = hook {
            hook(id);
        }
    }

    fn notify_firewall_reconcile(&self, action: FirewallCleanupAction) {
        let hook = self.firewall_reconcile.lock().clone();
        if let Some(hook) = hook {
            hook(action);
        }
    }

    /// Whether this startup began with neither a saved config nor a completed
    /// onboarding marker.
    pub(crate) fn is_fresh_install(&self) -> bool {
        self.fresh_install
    }

    /// Make these settings drive the process-wide network policy from now on.
    pub(crate) fn drive_network_policy(&self) {
        self.network_policy
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.apply_network_policy(&self.app());
    }

    fn apply_network_policy(&self, app: &AppSettings) {
        if self
            .network_policy
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            irori_core::net::configure(app.network_mode, 0);
        }
    }

    /// Current application settings (cheap snapshot).
    pub fn app(&self) -> Arc<AppSettings> {
        self.app.read().clone()
    }

    /// Mutate and persist application settings.
    pub fn update_app(&self, f: impl FnOnce(&mut AppSettings)) {
        if let Err(e) = self.commit_app(
            |app| {
                f(app);
                Ok(())
            },
            false,
            &Paths::get().settings_file(),
        ) {
            tracing::error!("saving settings: {e:#}");
        }
    }

    // Serialize read-modify-write without blocking snapshot readers on disk.
    // Keep and appearance profiles require durability before publication. Other preferences
    // retain the existing best-effort behavior if the config is unwritable.
    fn commit_app(
        &self,
        f: impl FnOnce(&mut AppSettings) -> anyhow::Result<()>,
        required: bool,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let writer = self.app_writer.lock();
        let prev = self.app();
        let mut next = (*prev).clone();
        f(&mut next)?;
        if required {
            irori_packs::options::checkpoint(&mut next.ui, &prev.ui);
        }
        irori_packs::options::sync_confirmed_look(&mut next.ui, &prev.ui);
        if next == *prev && !required {
            return Ok(());
        }
        let saved = json_store::write(path, &next);
        if (required && saved.is_err()) || next == *prev {
            return saved;
        }
        let snapshot = Arc::new(next);
        *self.app.write() = snapshot.clone();
        self.app_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        self.apply_network_policy(&snapshot);
        drop(writer);
        let switched_to_temp = prev.firewall_mode == FirewallMode::Persistent
            && snapshot.firewall_mode == FirewallMode::Temporary;
        let global_sandbox_changed =
            sandbox_firewall_reconcile_needed(prev.game.sandbox, snapshot.game.sandbox);
        if switched_to_temp || global_sandbox_changed || store_no_network_disabled(&prev, &snapshot)
        {
            self.notify_firewall_reconcile(FirewallCleanupAction::ModeOrGlobalChanged {
                new_mode: snapshot.firewall_mode,
            });
        }
        self.bus.emit(Event::SettingsChanged);
        saved
    }

    /// Replace all settings (import).
    pub fn replace_app(&self, settings: AppSettings) {
        self.update_app(|s| *s = settings);
    }

    pub fn overrides(&self, id: &GameId) -> GameSettingsOverrides {
        if let Some(o) = self.overrides.read().get(id) {
            return o.clone();
        }
        if self.missing_overrides.read().contains(id) {
            return GameSettingsOverrides::default();
        }
        let loaded: GameSettingsOverrides =
            json_store::read_or_default(&Paths::get().game_settings_file(id));
        if loaded.0.is_empty() {
            let mut missing = self.missing_overrides.write();
            if missing.len() < MAX_MISSING_OVERRIDES {
                missing.insert(id.clone());
            }
            return loaded;
        }
        self.missing_overrides.write().remove(id);
        self.overrides
            .write()
            .entry(id.clone())
            .or_insert(loaded)
            .clone()
    }

    /// `id`'s overrides when they were read already, without reading the
    /// file: for the UI thread, which must not wait on the disk.
    pub fn cached_overrides(&self, id: &GameId) -> Option<GameSettingsOverrides> {
        self.overrides.read().get(id).cloned()
    }

    /// Read one string override for `id` without cloning or JSON-merging the
    /// full `GameSettings` struct. Reads the per-game file once on cache miss.
    pub fn game_string_override(&self, id: &GameId, key: &str) -> Option<String> {
        if let Some(o) = self.overrides.read().get(id) {
            return o.0.get(key).and_then(|v| v.as_str()).map(ToOwned::to_owned);
        }
        if self.missing_overrides.read().contains(id) {
            return None;
        }
        let loaded: GameSettingsOverrides =
            json_store::read_or_default(&Paths::get().game_settings_file(id));
        if loaded.0.is_empty() {
            let mut missing = self.missing_overrides.write();
            if missing.len() < MAX_MISSING_OVERRIDES {
                missing.insert(id.clone());
            }
            return None;
        }
        let value = loaded
            .0
            .get(key)
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        self.missing_overrides.write().remove(id);
        self.overrides.write().entry(id.clone()).or_insert(loaded);
        value
    }

    /// Effective settings of a game: global defaults (with per-store sandbox
    /// defaults and managed prefix settings overlaid) plus its per-game overrides.
    pub fn game(&self, id: &GameId) -> GameSettings {
        let o = self.overrides(id);
        o.apply(&self.base_for_game(&self.app(), id, &o))
    }

    /// Set (`Some`) or reset to the global default (`None`) one setting key.
    pub fn set_game_value(&self, id: &GameId, key: &str, value: Option<Value>) {
        let mut o = self.overrides(id);
        match value {
            Some(v) => o.set(key, v),
            None => o.reset(key),
        }
        self.store_overrides(id, o);
    }

    /// Drop the game's own prefix after that prefix was deleted, so a
    /// reinstall offers the defaults' prefix instead of a missing folder.
    pub(crate) fn forget_prefix(&self, id: &GameId) {
        if self.overrides(id).is_overridden("winePrefix") {
            self.set_game_value(id, "winePrefix", None);
        }
    }

    /// Store effective settings for a game, keeping only what differs from
    /// defaults + managed prefix layer.
    pub fn set_game(&self, id: &GameId, effective: &GameSettings) {
        let app = self.app();
        let mut probe = self.overrides(id);
        if effective.wine_prefix != app.game.wine_prefix {
            probe.set("winePrefix", Value::String(effective.wine_prefix.clone()));
        } else {
            probe.reset("winePrefix");
        }
        let o = GameSettingsOverrides::diff(&self.base_for_game(&app, id, &probe), effective);
        self.store_overrides(id, o);
    }

    pub fn replace_overrides(&self, id: &GameId, overrides: GameSettingsOverrides) {
        self.store_overrides_inner(id, overrides, true);
    }

    /// Replace `id`'s overrides without firing automatic prefix-snapshot hooks
    /// (used by backup restores, prefix reattachment, settings import, and Undo).
    pub fn replace_overrides_silent(&self, id: &GameId, overrides: GameSettingsOverrides) {
        self.store_overrides_inner(id, overrides, false);
    }

    /// Monotonic revision bumped on every per-game override write, reset, or
    /// removal. Used by Library Sync to skip disk scans when nothing changed.
    pub fn game_settings_revision(&self) -> u64 {
        self.game_settings_rev
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Collect `(game_key, steam_app_id)` for `ids` without probing missing
    /// per-game override files or cloning full `GameSettings` structs.
    pub(crate) fn steam_link_choices(&self, ids: &[GameId]) -> Vec<(String, String)> {
        if ids.is_empty() {
            return Vec::new();
        }
        let default_choice = self.app().game.steam_app_id.clone();
        let has_default = !default_choice.trim().is_empty();
        let cached_ids: std::collections::HashSet<GameId> =
            self.overrides.read().keys().cloned().collect();
        let disk_files = existing_game_settings_files();
        if !has_default && cached_ids.is_empty() && disk_files.is_empty() {
            return Vec::new();
        }
        let mut choices = Vec::new();
        for id in ids {
            let has_override = cached_ids.contains(id)
                || disk_files.get(id.runner.id()).is_some_and(|stems| {
                    stems.contains(irori_core::paths::sanitize(&id.app_name).as_str())
                });
            let choice = if has_override {
                self.game_string_override(id, crate::steam_link::LINK_KEY)
                    .unwrap_or_else(|| default_choice.clone())
            } else if has_default {
                default_choice.clone()
            } else {
                continue;
            };
            if !choice.trim().is_empty() {
                choices.push((id.key(), choice));
            }
        }
        choices
    }

    /// Game IDs whose overrides are currently cached in memory.
    pub fn cached_game_ids(&self) -> Vec<GameId> {
        self.overrides.read().keys().cloned().collect()
    }

    /// Read all persisted per-game settings files under `<config>/games/`
    /// (merging cached in-memory overrides). Call off the UI thread.
    pub fn disk_game_overrides(&self) -> std::collections::BTreeMap<GameId, GameSettingsOverrides> {
        let mut out = std::collections::BTreeMap::new();
        let root = Paths::get().config.join("games");
        if let Ok(runners) = std::fs::read_dir(&root) {
            for runner_entry in runners.flatten() {
                let runner_name = runner_entry.file_name().to_string_lossy().into_owned();
                let Some(runner) = Runner::from_id(&runner_name) else {
                    continue;
                };
                let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
                    continue;
                };
                for file_entry in files.flatten() {
                    let path = file_entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let loaded: GameSettingsOverrides = json_store::read_or_default(&path);
                    if !loaded.0.is_empty() {
                        out.insert(GameId::new(runner.clone(), stem), loaded);
                    }
                }
            }
        }
        for (id, cached) in self.overrides.read().iter() {
            if cached.0.is_empty() {
                out.remove(id);
            } else {
                out.insert(id.clone(), cached.clone());
            }
        }
        out
    }

    /// Forget a game's overrides (uninstall with settings removal).
    pub fn remove_game(&self, id: &GameId) {
        self.overrides.write().remove(id);
        self.missing_overrides.write().remove(id);
        let _ = std::fs::remove_file(Paths::get().game_settings_file(id));
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        self.bus.emit(Event::GameSettingsChanged(id.clone()));
    }

    /// Drop every game's overrides so all games follow the global defaults.
    pub fn reset_all_games(&self) {
        let ids: Vec<GameId> = self.overrides.write().drain().map(|(id, _)| id).collect();
        self.missing_overrides.write().clear();
        let dir = Paths::get().config.join("games");
        if let Err(e) = irori_core::fs_guard::remove_dir_all(&dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("resetting game settings: {e}");
        }
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        for id in ids {
            self.bus.emit(Event::GameSettingsChanged(id));
        }
        self.notify_firewall_reconcile(FirewallCleanupAction::ModeOrGlobalChanged {
            new_mode: self.app().firewall_mode,
        });
        self.bus.emit(Event::SettingsChanged);
    }

    /// Launch presets: Irori's own for this system, then the user's.
    pub fn launch_presets(&self) -> Vec<LaunchPreset> {
        let mut presets = irori_core::launch_extras::builtin_presets(HostPlatform::current());
        presets.extend(self.app().launch_presets.iter().cloned());
        presets
    }

    /// Save the launch settings one game sets (`Some`), or the defaults that
    /// differ from Irori's own (`None`), as a new preset named `name`.
    /// Fails when there is nothing to save.
    pub fn save_launch_preset(
        &self,
        name: &str,
        from: Option<&GameId>,
    ) -> anyhow::Result<LaunchPreset> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Name the preset");
        let overrides = match from {
            Some(id) => self.overrides(id),
            None => GameSettingsOverrides::diff(&GameSettings::default(), &self.app().game),
        };
        let id = format!(
            "user:{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        );
        let preset = LaunchPreset::capture(id, name.to_string(), &overrides);
        anyhow::ensure!(
            !preset.values.is_empty(),
            "These settings don't change any launch setting a preset can hold yet"
        );
        let saved = preset.clone();
        self.update_app(|a| a.launch_presets.push(saved));
        Ok(preset)
    }

    /// Remove one of the user's presets. Games it was applied to keep the
    /// settings it wrote.
    pub fn remove_launch_preset(&self, preset: &str) {
        self.update_app(|a| a.launch_presets.retain(|p| p.id != preset));
    }

    /// Apply a preset to each game: only the settings it holds become
    /// overrides, so the rest keeps following the defaults. Reads each
    /// game's settings file; call off the UI thread.
    pub fn apply_launch_preset(&self, preset: &LaunchPreset, games: &[GameId]) {
        let defaults = self.app().game.clone();
        for id in games {
            let next = preset.apply_to_game(&defaults, &self.overrides(id));
            self.store_overrides(id, next);
        }
    }

    /// Apply a preset to the defaults every game inherits.
    pub fn apply_launch_preset_to_defaults(&self, preset: &LaunchPreset) {
        self.update_app(|a| a.game = preset.apply_to_defaults(&a.game));
    }

    fn store_overrides(&self, id: &GameId, o: GameSettingsOverrides) {
        self.store_overrides_inner(id, o, true);
    }

    fn store_overrides_inner(&self, id: &GameId, o: GameSettingsOverrides, fire_wine_hook: bool) {
        let app = self.app();
        let (prev_sb, next_sb, wine_changed) = {
            let prev = self.overrides(id);
            let prev_eff = prev.apply(&self.base_for_game(&app, id, &prev));
            let next_eff = o.apply(&self.base_for_game(&app, id, &o));
            let changed = fire_wine_hook
                && (prev_eff.wine_version.bin != next_eff.wine_version.bin
                    || prev_eff.wine_version.name != next_eff.wine_version.name
                    || prev_eff.wine_version.kind != next_eff.wine_version.kind);
            (prev_eff.sandbox, next_eff.sandbox, changed)
        };
        let path = Paths::get().game_settings_file(id);
        // Legacy group objects express a complete snapshot. Keep an untouched,
        // per-game recovery copy before the first edit to these groups.
        let previous = self.overrides(id);
        if ["gamescope", "iroriReplay"]
            .iter()
            .any(|&key| previous.0.contains_key(key) && previous.0.get(key) != o.0.get(key))
            && path.is_file()
        {
            let backup = path.with_extension("json.pre-v32");
            if !backup.exists()
                && let Err(e) = std::fs::read(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| json_store::write_bytes(&backup, &bytes))
            {
                tracing::error!("preserving original settings for {id}: {e:#}");
                return;
            }
        }
        let res = if o.0.is_empty() {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            }
        } else {
            json_store::write(&path, &o)
        };
        if let Err(e) = res {
            tracing::error!("saving settings of {id}: {e:#}");
        }
        self.missing_overrides.write().remove(id);
        self.overrides.write().insert(id.clone(), o);
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        if sandbox_firewall_reconcile_needed(prev_sb, next_sb) {
            self.notify_firewall_reconcile(FirewallCleanupAction::GameDisabled {
                game_key: id.key(),
            });
        }
        if wine_changed {
            self.notify_wine_version_changed(id.clone());
        }
        self.bus.emit(Event::GameSettingsChanged(id.clone()));
    }
}

#[cfg(test)]
mod tests;
