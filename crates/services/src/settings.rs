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
    /// True when neither `config.json` nor `onboarding-done` existed at load
    /// time (a brand-new install).
    fresh_install: bool,
    /// Whether these settings drive the process-wide network policy
    /// (`irori_core::net`): the app's and the command line's do; tests'
    /// backends don't, so one test working offline can't reach another.
    network_policy: std::sync::atomic::AtomicBool,
    /// Loaded lazily per game; absent key = not loaded yet.
    overrides: RwLock<HashMap<GameId, GameSettingsOverrides>>,
    /// Bumped whenever any per-game override changes so sync detects edits in O(1).
    game_settings_rev: std::sync::atomic::AtomicU64,
    firewall_reconcile: Mutex<Option<FirewallHook>>,
    wine_version_changed: Mutex<Option<WineVersionHook>>,
    bus: EventBus,
}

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

impl SettingsService {
    pub(crate) fn load(bus: EventBus) -> Self {
        let path = Paths::get().settings_file();
        let onboarding_done = Paths::get().state_dir().join("onboarding-done");
        let fresh_install = !path.exists() && !onboarding_done.exists();
        let mut app: AppSettings = json_store::read_or_default(&path);
        if path.exists()
            && let Ok(Some(raw)) = json_store::read::<Value>(&path)
        {
            apply_legacy_migrations(&raw, &mut app);
        }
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
            app: RwLock::new(Arc::new(app)),
            overrides: RwLock::new(HashMap::new()),
            game_settings_rev: std::sync::atomic::AtomicU64::new(0),
            firewall_reconcile: Mutex::new(None),
            wine_version_changed: Mutex::new(None),
            bus,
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
        let (prev, snapshot) = {
            let mut guard = self.app.write();
            let prev = (**guard).clone();
            let mut next = prev.clone();
            f(&mut next);
            if next == prev {
                return;
            }
            *guard = Arc::new(next);
            (prev, guard.clone())
        };
        // Before anyone hears of the change: what is asked next follows it.
        self.apply_network_policy(&snapshot);
        if let Err(e) = json_store::write(&Paths::get().settings_file(), &*snapshot) {
            tracing::error!("saving settings: {e:#}");
        }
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
    }

    /// Replace all settings (import).
    pub fn replace_app(&self, settings: AppSettings) {
        self.update_app(|s| *s = settings);
    }

    pub fn overrides(&self, id: &GameId) -> GameSettingsOverrides {
        if let Some(o) = self.overrides.read().get(id) {
            return o.clone();
        }
        let loaded: GameSettingsOverrides =
            json_store::read_or_default(&Paths::get().game_settings_file(id));
        if loaded.0.is_empty() {
            return loaded;
        }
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
        let loaded: GameSettingsOverrides =
            json_store::read_or_default(&Paths::get().game_settings_file(id));
        if loaded.0.is_empty() {
            return None;
        }
        let value = loaded
            .0
            .get(key)
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        self.overrides.write().entry(id.clone()).or_insert(loaded);
        value
    }

    /// Effective settings of a game: global defaults (with per-store sandbox
    /// defaults overlaid) plus its per-game overrides.
    pub fn game(&self, id: &GameId) -> GameSettings {
        let defaults = defaults_for_game(&self.app(), &id.runner);
        self.overrides(id).apply(&defaults)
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
    /// defaults (including per-store sandbox defaults).
    pub fn set_game(&self, id: &GameId, effective: &GameSettings) {
        let defaults = defaults_for_game(&self.app(), &id.runner);
        let o = GameSettingsOverrides::diff(&defaults, effective);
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
            .load(std::sync::atomic::Ordering::Relaxed)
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
        let _ = std::fs::remove_file(Paths::get().game_settings_file(id));
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.bus.emit(Event::GameSettingsChanged(id.clone()));
    }

    /// Drop every game's overrides so all games follow the global defaults.
    pub fn reset_all_games(&self) {
        let ids: Vec<GameId> = self.overrides.write().drain().map(|(id, _)| id).collect();
        let dir = Paths::get().config.join("games");
        if let Err(e) = irori_core::fs_guard::remove_dir_all(&dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("resetting game settings: {e}");
        }
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
        let defaults = defaults_for_game(&app, &id.runner);
        let (prev_sb, next_sb, wine_changed) = {
            let prev = self.overrides(id);
            let prev_eff = prev.apply(&defaults);
            let next_eff = o.apply(&defaults);
            let changed = fire_wine_hook
                && (prev_eff.wine_version.bin != next_eff.wine_version.bin
                    || prev_eff.wine_version.name != next_eff.wine_version.name
                    || prev_eff.wine_version.kind != next_eff.wine_version.kind);
            (prev_eff.sandbox, next_eff.sandbox, changed)
        };
        let path = Paths::get().game_settings_file(id);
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
        self.overrides.write().insert(id.clone(), o);
        self.game_settings_rev
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
mod tests {
    use super::legacy_steam_was_hidden;

    #[test]
    fn migrates_legacy_hidden_steam_only_when_steam_local_is_absent() {
        let legacy_hidden = serde_json::json!({
            "iroriUi": { "stores": { "steam": false } }
        });
        assert!(legacy_steam_was_hidden(&legacy_hidden));

        let legacy_shown = serde_json::json!({
            "iroriUi": { "stores": { "steam": true } }
        });
        assert!(!legacy_steam_was_hidden(&legacy_shown));

        let explicit_on = serde_json::json!({
            "iroriSteamLocal": true,
            "iroriUi": { "stores": { "steam": false } }
        });
        assert!(!legacy_steam_was_hidden(&explicit_on));

        let empty = serde_json::json!({});
        assert!(!legacy_steam_was_hidden(&empty));
    }

    #[test]
    fn read_paths_do_not_insert_empty_overrides_into_cache() {
        let svc = super::SettingsService {
            fresh_install: false,
            network_policy: std::sync::atomic::AtomicBool::new(false),
            app: parking_lot::RwLock::new(std::sync::Arc::new(
                irori_core::settings::AppSettings::default(),
            )),
            overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
            game_settings_rev: std::sync::atomic::AtomicU64::new(0),
            firewall_reconcile: parking_lot::Mutex::new(None),
            wine_version_changed: parking_lot::Mutex::new(None),
            bus: irori_core::EventBus::new(),
        };
        let id = irori_core::GameId::new(
            irori_core::Runner::Sideload,
            "definitely-missing-game-override-test",
        );
        assert!(svc.overrides(&id).0.is_empty());
        assert!(svc.game_string_override(&id, "winePrefix").is_none());
        assert!(svc.overrides.read().is_empty());
    }

    #[test]
    fn settings_changes_emit_firewall_cleanup_actions() {
        crate::tests::isolate_paths();
        let svc = super::SettingsService {
            fresh_install: false,
            network_policy: std::sync::atomic::AtomicBool::new(false),
            app: parking_lot::RwLock::new(std::sync::Arc::new(
                irori_core::settings::AppSettings::default(),
            )),
            overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
            game_settings_rev: std::sync::atomic::AtomicU64::new(0),
            firewall_reconcile: parking_lot::Mutex::new(None),
            wine_version_changed: parking_lot::Mutex::new(None),
            bus: irori_core::EventBus::new(),
        };
        let events = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink = events.clone();
        svc.set_firewall_reconcile(std::sync::Arc::new(move |action| {
            sink.lock().push(action);
        }));

        let id = irori_core::GameId::new(irori_core::Runner::Gog, "hades");
        svc.set_game_value(
            &id,
            "iroriSandbox",
            Some(serde_json::json!({"noNetwork": true, "noHome": false})),
        );
        assert!(events.lock().is_empty());

        svc.set_game_value(
            &id,
            "iroriSandbox",
            Some(serde_json::json!({"noNetwork": false, "noHome": false})),
        );
        assert_eq!(
            *events.lock(),
            vec![super::FirewallCleanupAction::GameDisabled { game_key: id.key() }]
        );

        events.lock().clear();
        svc.update_app(|a| a.game.sandbox.no_network = true);
        assert!(events.lock().is_empty());
        svc.update_app(|a| a.game.sandbox.no_network = false);
        assert_eq!(
            *events.lock(),
            vec![super::FirewallCleanupAction::ModeOrGlobalChanged {
                new_mode: super::FirewallMode::Persistent,
            }]
        );

        events.lock().clear();
        svc.update_app(|a| a.firewall_mode = super::FirewallMode::Temporary);
        assert_eq!(
            *events.lock(),
            vec![super::FirewallCleanupAction::ModeOrGlobalChanged {
                new_mode: super::FirewallMode::Temporary,
            }]
        );

        // Overriding `noHome = false` under default `{noNetwork: true, noHome: true}`
        // preserves `noNetwork = true` and emits `GameDisabled` so stale SID WFP rules
        // can be reconciled when moving to per-app WFP.
        svc.update_app(|a| {
            a.firewall_mode = super::FirewallMode::Persistent;
            a.game.sandbox = irori_core::SandboxSettings {
                no_network: true,
                no_home: true,
            };
        });
        let id2 = irori_core::GameId::new(irori_core::Runner::Gog, "celeste");
        events.lock().clear();
        svc.set_game_value(
            &id2,
            "iroriSandbox",
            Some(serde_json::json!({"noHome": false})),
        );
        assert_eq!(
            svc.game(&id2).sandbox,
            irori_core::SandboxSettings {
                no_network: true,
                no_home: false,
            }
        );
        assert_eq!(
            *events.lock(),
            vec![super::FirewallCleanupAction::GameDisabled {
                game_key: id2.key()
            }]
        );
    }

    #[test]
    fn game_and_set_game_preserve_explicit_false_overrides_over_store_sandbox() {
        crate::tests::isolate_paths();
        let svc = super::SettingsService {
            fresh_install: false,
            network_policy: std::sync::atomic::AtomicBool::new(false),
            app: parking_lot::RwLock::new(std::sync::Arc::new(
                irori_core::settings::AppSettings::default(),
            )),
            overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
            game_settings_rev: std::sync::atomic::AtomicU64::new(0),
            firewall_reconcile: parking_lot::Mutex::new(None),
            wine_version_changed: parking_lot::Mutex::new(None),
            bus: irori_core::EventBus::new(),
        };
        let store_sb = irori_core::SandboxSettings {
            no_network: true,
            no_home: true,
        };
        svc.update_app(|a| {
            a.store_sandbox
                .insert(irori_core::Runner::Gog.id().to_string(), store_sb);
        });

        let id = irori_core::GameId::new(irori_core::Runner::Gog, "store-override-test");
        // Without a per-game override, `game(&id)` inherits `store_sandbox`.
        assert_eq!(svc.game(&id).sandbox, store_sb);

        // Explicitly disabling sandbox flags via `set_game` must persist the
        // `false` override even though `app.game.sandbox` is already false.
        let mut off = svc.game(&id);
        off.sandbox = irori_core::SandboxSettings::default();
        svc.set_game(&id, &off);

        assert!(svc.overrides(&id).is_overridden("iroriSandbox"));
        assert_eq!(
            svc.game(&id).sandbox,
            irori_core::SandboxSettings::default()
        );

        // Setting back to match `store_sandbox` drops the redundant override.
        let mut back = svc.game(&id);
        back.sandbox = store_sb;
        svc.set_game(&id, &back);
        assert!(!svc.overrides(&id).is_overridden("iroriSandbox"));
        assert_eq!(svc.game(&id).sandbox, store_sb);
    }

    #[test]
    fn legacy_steam_china_migration_promotes_flag_and_stays_off_after_disable() {
        let raw: serde_json::Value = serde_json::json!({
            "iroriSteamClientArgs": "-steamchina -nochatui"
        });
        let mut app: irori_core::settings::AppSettings =
            serde_json::from_value(raw.clone()).expect("parses legacy config");
        super::apply_legacy_migrations(&raw, &mut app);
        assert!(app.steam_china);
        assert_eq!(app.steam_client_args, "-nochatui");

        // Disabling Steam China and persisting drops both `iroriSteamChina`
        // and the legacy `-steamchina` token so reload does not re-enable it.
        app.steam_china = false;
        let saved: serde_json::Value = serde_json::to_value(&app).expect("serializes");
        assert!(saved.get("iroriSteamChina").is_none());
        let mut reloaded: irori_core::settings::AppSettings =
            serde_json::from_value(saved.clone()).expect("reloads");
        super::apply_legacy_migrations(&saved, &mut reloaded);
        assert!(!reloaded.steam_china);
        assert_eq!(reloaded.steam_client_args, "-nochatui");

        // Explicit `iroriSteamChina: false` suppresses legacy migration even
        // if the user deliberately keeps `-steamchina` in freeform flags.
        let explicit_false: serde_json::Value = serde_json::json!({
            "iroriSteamChina": false,
            "iroriSteamClientArgs": "-steamchina"
        });
        let mut kept: irori_core::settings::AppSettings =
            serde_json::from_value(explicit_false.clone()).expect("parses explicit false");
        super::apply_legacy_migrations(&explicit_false, &mut kept);
        assert!(!kept.steam_china);
        assert_eq!(kept.steam_client_args, "-steamchina");
    }
}
