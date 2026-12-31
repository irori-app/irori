//! Sparse per-game setting overrides layered over global [`GameSettings`].
//!
//! Loading rewrites legacy pre-release `ember*` keys to `irori*`. Applying
//! overrides deep-merges `iroriEngineOptions` per emulator and merges keyed
//! lists (environment variables, wrappers, companion programs) through
//! [`crate::merged_lists`] rather than replacing default entries wholesale.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::merged_lists;

use super::{GameSettings, HIDDEN_DETAIL_ROWS_KEY};

/// Override key for per-game manual RetroAchievements game ID
/// ([`GameSettings::ra_game_id`]).
pub const RA_GAME_ID_KEY: &str = "iroriRaGameId";

/// Sparse per-game settings: only the keys a user changed for that game.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Map<String, Value>", into = "Map<String, Value>")]
pub struct GameSettingsOverrides(pub Map<String, Value>);

impl From<Map<String, Value>> for GameSettingsOverrides {
    /// Irori was called Ember before its first release; its own keys were
    /// `ember…`, so files written then keep their overrides.
    fn from(map: Map<String, Value>) -> Self {
        Self(
            map.into_iter()
                .map(|(k, v)| match k.strip_prefix("ember") {
                    Some(rest) if rest.starts_with(char::is_uppercase) => {
                        (format!("irori{rest}"), v)
                    }
                    _ => (k, v),
                })
                .collect(),
        )
    }
}

impl From<GameSettingsOverrides> for Map<String, Value> {
    fn from(overrides: GameSettingsOverrides) -> Self {
        overrides.0
    }
}

impl GameSettingsOverrides {
    /// Effective settings: `defaults` with these overrides applied.
    pub fn apply(&self, defaults: &GameSettings) -> GameSettings {
        if self.0.is_empty() {
            return defaults.clone();
        }
        #[expect(clippy::expect_used, reason = "settings serialize")]
        let mut base = serde_json::to_value(defaults).expect("settings serialize");
        if let Value::Object(map) = &mut base {
            for (k, v) in &self.0 {
                // These groups have independent leaf controls. Existing full
                // objects still provide every key, sparse ones inherit missing keys.
                if matches!(k.as_str(), "gamescope" | "iroriReplay")
                    && let (Some(Value::Object(base)), Value::Object(fields)) = (map.get_mut(k), v)
                {
                    base.extend(fields.clone());
                    continue;
                }
                // Emulator options merge per emulator and option, so a game
                // that sets one option keeps the defaults of the others.
                if k == "iroriEngineOptions"
                    && let (Some(Value::Object(base)), Value::Object(set)) = (map.get_mut(k), v)
                {
                    for (engine, options) in set {
                        match (base.get_mut(engine), options) {
                            (Some(Value::Object(b)), Value::Object(o)) => {
                                b.extend(o.iter().map(|(k, v)| (k.clone(), v.clone())))
                            }
                            _ => {
                                base.insert(engine.clone(), options.clone());
                            }
                        }
                    }
                    continue;
                }
                // Sandbox flags (`noNetwork`, `noHome`) merge per leaf so a
                // per-game override on one flag keeps inheriting the other.
                if k == "iroriSandbox"
                    && let (Some(Value::Object(base)), Value::Object(set)) = (map.get_mut(k), v)
                {
                    base.extend(set.iter().map(|(k, v)| (k.clone(), v.clone())));
                    continue;
                }
                // Variables, wrappers and programs hold the game's own
                // entries, laid over the defaults' (`merged_lists`).
                if let Some(field) = merged_lists::key_field(k) {
                    let merged = merged_lists::merge(map.get(k), v, field);
                    map.insert(k.clone(), merged);
                    continue;
                }
                map.insert(k.clone(), v.clone());
            }
        }
        serde_json::from_value(base).unwrap_or_else(|_| defaults.clone())
    }

    /// Overrides that turn `defaults` into `effective`: every key whose value
    /// differs, lists that merge by key as the game's own entries.
    pub fn diff(defaults: &GameSettings, effective: &GameSettings) -> Self {
        #[expect(clippy::expect_used, reason = "settings serialize")]
        let (Value::Object(d), Value::Object(e)) = (
            serde_json::to_value(defaults).expect("settings serialize"),
            serde_json::to_value(effective).expect("settings serialize"),
        ) else {
            return Self::default();
        };
        Self(
            e.into_iter()
                .filter_map(|(k, v)| {
                    let value = override_of(&d, &k, v)?;
                    Some((k, value))
                })
                .collect(),
        )
    }

    /// What to store for `key` so the game reads `value` over `defaults`:
    /// `None` when that is the default, the game's own entries for a list
    /// that merges by key, else `value` itself.
    pub fn override_value(defaults: &GameSettings, key: &str, value: Value) -> Option<Value> {
        #[expect(clippy::expect_used, reason = "settings serialize")]
        let Value::Object(d) = serde_json::to_value(defaults).expect("settings serialize") else {
            return Some(value);
        };
        override_of(&d, key, value)
    }

    pub fn is_overridden(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.0.insert(key.to_string(), value);
    }

    pub fn reset(&mut self, key: &str) {
        self.0.remove(key);
    }

    /// Manual RetroAchievements game ID override (`iroriRaGameId`), if set to a positive ID.
    pub fn ra_game_id(&self) -> Option<u64> {
        self.0
            .get(RA_GAME_ID_KEY)
            .and_then(Value::as_u64)
            .filter(|id| *id > 0)
    }

    /// Set or clear the manual RetroAchievements game ID override (`iroriRaGameId`).
    pub fn set_ra_game_id(&mut self, id: Option<u64>) {
        match id.filter(|id| *id > 0) {
            Some(id) => self.set(RA_GAME_ID_KEY, Value::from(id)),
            None => self.reset(RA_GAME_ID_KEY),
        }
    }

    /// Per-game Details rows override (`iroriHiddenDetailRows`), if set.
    /// `None` inherits global `UiPrefs::hidden_detail_rows`.
    pub fn hidden_detail_rows(&self) -> Option<Vec<String>> {
        self.0.get(HIDDEN_DETAIL_ROWS_KEY).and_then(|v| {
            v.as_array().map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
        })
    }

    /// Set (`Some`) or clear back to global defaults (`None`) the per-game
    /// Details rows override (`iroriHiddenDetailRows`).
    pub fn set_hidden_detail_rows(&mut self, rows: Option<Vec<String>>) {
        match rows {
            Some(list) => self.set(HIDDEN_DETAIL_ROWS_KEY, Value::from(list)),
            None => self.reset(HIDDEN_DETAIL_ROWS_KEY),
        }
    }

    /// Merge player launch options imported from an external launcher
    /// (RecompLauncher or Quiver) without overwriting any setting already
    /// customized in Irori. Returns `true` if at least one override changed.
    pub fn merge_external_launch_options(
        &mut self,
        args: Option<&str>,
        env: &[(String, String)],
        wrappers: &[(String, String)],
        game_mode: bool,
        mangohud: bool,
    ) -> bool {
        let mut changed = false;

        if let Some(arg_str) = args.map(str::trim).filter(|s| !s.is_empty()) {
            let has_args = self
                .0
                .get("launcherArgs")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|s| !s.is_empty());
            if !has_args {
                self.set("launcherArgs", Value::String(arg_str.to_owned()));
                changed = true;
            }
        }

        if !env.is_empty() {
            let mut list: Vec<Value> = self
                .0
                .get("enviromentOptions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut env_changed = false;
            for (k, v) in env {
                let key = k.trim();
                if key.is_empty() {
                    continue;
                }
                let exists = list
                    .iter()
                    .any(|item| item.get("key").and_then(Value::as_str) == Some(key));
                if !exists {
                    list.push(serde_json::json!({ "key": key, "value": v }));
                    env_changed = true;
                }
            }
            if env_changed {
                self.set("enviromentOptions", Value::Array(list));
                changed = true;
            }
        }

        if !wrappers.is_empty() {
            let mut list: Vec<Value> = self
                .0
                .get("wrapperOptions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut wrap_changed = false;
            for (exe, w_args) in wrappers {
                let exe = exe.trim();
                if exe.is_empty() {
                    continue;
                }
                let exists = list
                    .iter()
                    .any(|item| item.get("exe").and_then(Value::as_str) == Some(exe));
                if !exists {
                    list.push(serde_json::json!({ "exe": exe, "args": w_args }));
                    wrap_changed = true;
                }
            }
            if wrap_changed {
                self.set("wrapperOptions", Value::Array(list));
                changed = true;
            }
        }

        if game_mode && !self.is_overridden("useGameMode") {
            self.set("useGameMode", Value::Bool(true));
            changed = true;
        }
        if mangohud && !self.is_overridden("showMangohud") {
            self.set("showMangohud", Value::Bool(true));
            changed = true;
        }

        changed
    }
}

fn override_of(defaults: &Map<String, Value>, key: &str, value: Value) -> Option<Value> {
    if key == "iroriSandbox"
        && let (Some(Value::Object(def)), Value::Object(val)) = (defaults.get(key), &value)
    {
        let diff: Map<String, Value> = val
            .iter()
            .filter(|(k, v)| def.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        return (!diff.is_empty()).then_some(Value::Object(diff));
    }
    match merged_lists::key_field(key) {
        Some(field) => merged_lists::own_entries(defaults.get(key), &value, field),
        None => (defaults.get(key) != Some(&value)).then_some(value),
    }
}
