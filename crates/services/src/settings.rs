//! Application settings and sparse per-game overrides, persisted as JSON.

use std::collections::HashMap;
use std::sync::Arc;

use irori_core::json_store;
use irori_core::settings::{AppSettings, GameSettings, GameSettingsOverrides};
use irori_core::{Event, EventBus, GameId, HostPlatform, LaunchPreset, Paths};
use parking_lot::RwLock;
use serde_json::Value;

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

impl SettingsService {
    pub fn load(bus: EventBus) -> Self {
        let path = Paths::get().settings_file();
        let onboarding_done = Paths::get().state_dir().join("onboarding-done");
        let fresh_install = !path.exists() && !onboarding_done.exists();
        let mut app: AppSettings = json_store::read_or_default(&path);
        if path.exists()
            && let Ok(Some(raw)) = json_store::read::<Value>(&path)
            && legacy_steam_was_hidden(&raw)
        {
            app.steam_local = false;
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
            bus,
        }
    }

    /// Whether this startup began with neither a saved config nor a completed
    /// onboarding marker.
    pub(crate) fn is_fresh_install(&self) -> bool {
        self.fresh_install
    }

    /// Make these settings drive the process-wide network policy from now on.
    pub fn drive_network_policy(&self) {
        self.network_policy
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.apply_network_policy(&self.app());
    }

    fn apply_network_policy(&self, app: &AppSettings) {
        if self
            .network_policy
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            irori_core::net::configure(app.network_mode, app.network_timeout);
        }
    }

    /// Current application settings (cheap snapshot).
    pub fn app(&self) -> Arc<AppSettings> {
        self.app.read().clone()
    }

    /// Mutate and persist application settings.
    pub fn update_app(&self, f: impl FnOnce(&mut AppSettings)) {
        let snapshot = {
            let mut guard = self.app.write();
            let mut next = (**guard).clone();
            f(&mut next);
            if next == **guard {
                return;
            }
            *guard = Arc::new(next);
            guard.clone()
        };
        // Before anyone hears of the change: what is asked next follows it.
        self.apply_network_policy(&snapshot);
        if let Err(e) = json_store::write(&Paths::get().settings_file(), &*snapshot) {
            tracing::error!("saving settings: {e:#}");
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

    /// Effective settings of a game: global defaults plus its overrides.
    pub fn game(&self, id: &GameId) -> GameSettings {
        self.overrides(id).apply(&self.app().game)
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
    pub fn forget_prefix(&self, id: &GameId) {
        if self.overrides(id).is_overridden("winePrefix") {
            self.set_game_value(id, "winePrefix", None);
        }
    }

    /// Store effective settings for a game, keeping only what differs from defaults.
    pub fn set_game(&self, id: &GameId, effective: &GameSettings) {
        let o = GameSettingsOverrides::diff(&self.app().game, effective);
        self.store_overrides(id, o);
    }

    pub fn replace_overrides(&self, id: &GameId, overrides: GameSettingsOverrides) {
        self.store_overrides(id, overrides);
    }

    /// Forget a game's overrides (uninstall with settings removal).
    pub fn remove_game(&self, id: &GameId) {
        self.overrides.write().remove(id);
        let _ = std::fs::remove_file(Paths::get().game_settings_file(id));
        self.bus.emit(Event::GameSettingsChanged(id.clone()));
    }

    /// Drop every game's overrides so all games follow the global defaults.
    pub fn reset_all_games(&self) {
        let ids: Vec<GameId> = self.overrides.write().drain().map(|(id, _)| id).collect();
        let dir = Paths::get().config.join("games");
        if let Err(e) = std::fs::remove_dir_all(&dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("resetting game settings: {e}");
        }
        for id in ids {
            self.bus.emit(Event::GameSettingsChanged(id));
        }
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
}
