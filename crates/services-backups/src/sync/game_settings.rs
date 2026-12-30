//! Portable per-game settings CRDT sync.
//!
//! Only keys in [`irori_settings_schema::SYNCABLE_GAME_SETTING_KEYS`] (sanitized through
//! [`irori_settings_schema::sanitize_syncable_game_setting`]) enter the sync registers.
//! Machine-local paths, scripts, wrappers, Wine builds, GPU bindings, and
//! display-specific settings always stay local and are preserved untouched
//! whenever remote overrides are applied.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::{GameId, Runner};
use irori_settings_schema::{GameSettings, GameSettingsOverrides, sanitize_syncable_game_setting};
use serde_json::{Map, Value};

use crate::Svc;

use super::merge::{Conflict, ConflictField, Dating, Lww, Millis, note, take};

/// Per-game, per-key LWW register map (`game_key -> setting_key -> Option<Value>`).
pub type GameSettingsRegisters = BTreeMap<String, Lww<String, Option<Value>>>;

/// Extract only portable, sanitized overrides from `overrides`.
pub fn extract_syncable(overrides: &GameSettingsOverrides) -> BTreeMap<String, Option<Value>> {
    overrides
        .0
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), Some(sanitize_syncable_game_setting(k, v)?))))
        .collect()
}

/// Build the `game_key -> setting_key -> Some(value)` view across all games.
pub fn portable_view(
    overrides: &BTreeMap<GameId, GameSettingsOverrides>,
) -> BTreeMap<String, BTreeMap<String, Option<Value>>> {
    let mut out = BTreeMap::new();
    for (id, map) in overrides {
        let syncable = extract_syncable(map);
        if !syncable.is_empty() {
            out.insert(id.key(), syncable);
        }
    }
    out
}

/// Record local portable per-game setting changes into `regs`.
/// Returns the number of keys whose register changed.
pub fn record_game_settings(
    regs: &mut GameSettingsRegisters,
    current: &BTreeMap<String, BTreeMap<String, Option<Value>>>,
    me: &str,
    dating: Dating,
) -> usize {
    let plain = match dating {
        Dating::BeforeSync => 0,
        Dating::At(t) => t,
    };
    let empty: BTreeMap<String, Option<Value>> = BTreeMap::new();
    let games: BTreeSet<String> = regs.keys().chain(current.keys()).cloned().collect();
    let mut changed = 0;
    for game in games {
        let now = current.get(&game).unwrap_or(&empty);
        let game_regs = regs.entry(game).or_default();
        changed += note(game_regs, now, me, |_| plain);
    }
    regs.retain(|_, game_regs| !game_regs.is_empty());
    changed
}

/// Outcome of merging local and remote per-game setting registers.
#[derive(Debug, Default)]
pub struct MergedGameSettings {
    pub registers: GameSettingsRegisters,
    pub conflicts: Vec<Conflict>,
    pub clock: Millis,
}

/// Merge local `regs` (after recording `current`) with every remote device's
/// `game_settings` registers.
pub fn merge_game_settings(
    local_regs: &GameSettingsRegisters,
    current: &BTreeMap<String, BTreeMap<String, Option<Value>>>,
    remotes: &[&GameSettingsRegisters],
    me: &str,
    now: Millis,
    clock: Millis,
    seeded: bool,
) -> MergedGameSettings {
    let dating = if seeded {
        Dating::At(now.max(clock + 1))
    } else {
        Dating::BeforeSync
    };
    let mut regs = local_regs.clone();
    record_game_settings(&mut regs, current, me, dating);

    let mut conflicts = Vec::new();
    let mut conflict_games = BTreeSet::new();
    for remote in remotes {
        for (game, theirs) in *remote {
            let ours = regs.entry(game.clone()).or_default();
            take(ours, theirs, |_key, mine, remote_reg| {
                if mine.by == me
                    && remote_reg.by != me
                    && remote_reg.over < mine.at
                    && conflict_games.insert(game.clone())
                {
                    conflicts.push(Conflict {
                        field: ConflictField::GameSetting,
                        subject: game.clone(),
                        category: None,
                        kept_from: remote_reg.by.clone(),
                        kept_at: remote_reg.at,
                    });
                }
            });
        }
    }

    let newest = regs
        .values()
        .flat_map(|m| m.values())
        .map(|r| r.at)
        .max()
        .unwrap_or(0);
    MergedGameSettings {
        registers: regs,
        conflicts,
        clock: clock.max(newest),
    }
}

/// Validate `value` against `GameSettings` deserialization for `key`.
fn is_valid_setting_value(defaults_obj: &Map<String, Value>, key: &str, value: &Value) -> bool {
    let mut probe = defaults_obj.clone();
    probe.insert(key.to_string(), value.clone());
    serde_json::from_value::<GameSettings>(Value::Object(probe)).is_ok()
}

/// One game whose local overrides changed after applying merged sync registers.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedGameSettings {
    pub id: GameId,
    pub next: GameSettingsOverrides,
    pub changed_fields: usize,
}

/// Compute updated local `GameSettingsOverrides` from merged `regs`, preserving
/// every machine-local key untouched and rejecting non-allowlisted or invalid values.
pub fn compute_applied_game_settings(
    regs: &GameSettingsRegisters,
    local: &BTreeMap<GameId, GameSettingsOverrides>,
    defaults_for: impl Fn(&Runner) -> GameSettings,
) -> Vec<AppliedGameSettings> {
    let mut defaults_cache: BTreeMap<Runner, Map<String, Value>> = BTreeMap::new();
    let mut updates = Vec::new();
    for (game_key, key_regs) in regs {
        let Some(id) = crate::backup::game_id(game_key) else {
            continue;
        };
        let defaults_obj = defaults_cache.entry(id.runner.clone()).or_insert_with(|| {
            serde_json::to_value(defaults_for(&id.runner))
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default()
        });
        let prev = local.get(&id).cloned().unwrap_or_default();
        let mut next = prev.clone();
        let mut changed_fields = 0;

        for (key, reg) in key_regs {
            if !irori_settings_schema::is_syncable_game_setting_key(key) {
                continue;
            }
            match &reg.value {
                Some(raw) => {
                    let Some(sanitized) = sanitize_syncable_game_setting(key, raw) else {
                        continue;
                    };
                    if !is_valid_setting_value(defaults_obj, key, &sanitized) {
                        continue;
                    }
                    if next.0.get(key) != Some(&sanitized) {
                        next.0.insert(key.clone(), sanitized);
                        changed_fields += 1;
                    }
                }
                None => {
                    if next.0.remove(key).is_some() {
                        changed_fields += 1;
                    }
                }
            }
        }
        if changed_fields > 0 {
            updates.push(AppliedGameSettings {
                id,
                next,
                changed_fields,
            });
        }
    }
    updates
}

impl Svc {
    /// Collect all non-empty per-game setting overrides across persisted files,
    /// known library games, and cached entries. Runs off the UI thread.
    pub(super) fn all_game_overrides_for_sync(&self) -> BTreeMap<GameId, GameSettingsOverrides> {
        let mut out = self.settings.disk_game_overrides();
        let mut ids: BTreeSet<GameId> = self.library().all_games().map(|g| g.id()).collect();
        ids.extend(
            self.userdata
                .snapshot()
                .first_seen
                .keys()
                .filter_map(|k| crate::backup::game_id(k)),
        );
        ids.extend(self.settings.cached_game_ids());
        for id in ids {
            let overrides = self.settings.overrides(&id);
            if !overrides.0.is_empty() {
                out.insert(id, overrides);
            }
        }
        out
    }

    /// Merge remote portable per-game settings with local overrides and apply
    /// any incoming changes silently without touching machine-local keys.
    pub(super) fn sync_game_settings_pass(
        &self,
        local_regs: &GameSettingsRegisters,
        remotes: &[&GameSettingsRegisters],
        me: &str,
        now: Millis,
        clock: Millis,
        seeded: bool,
    ) -> (MergedGameSettings, usize) {
        let local_overrides = self.all_game_overrides_for_sync();
        let current = portable_view(&local_overrides);
        let merged = merge_game_settings(local_regs, &current, remotes, me, now, clock, seeded);
        let app = self.settings.app();
        let updates =
            compute_applied_game_settings(&merged.registers, &local_overrides, |runner| {
                let mut defaults = app.game.clone();
                defaults.sandbox = app.store_sandbox_for(runner);
                defaults
            });
        let mut fields_changed = 0;
        for update in updates {
            fields_changed += update.changed_fields;
            self.settings
                .replace_overrides_silent(&update.id, update.next);
        }
        (merged, fields_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn overrides(val: Value) -> GameSettingsOverrides {
        GameSettingsOverrides(val.as_object().cloned().unwrap_or_default())
    }

    #[test]
    fn merges_disjoint_keys_without_conflict_and_preserves_local_only_keys() {
        let id = GameId::new(Runner::Gog, "hades");
        let a_local = BTreeMap::from([(
            id.clone(),
            overrides(json!({
                "launcherArgs": "-dx11",
                "winePrefix": "/home/alice/pfx",
                "beforeLaunchScriptPath": "/home/alice/run.sh"
            })),
        )]);
        let b_local = BTreeMap::from([(
            id.clone(),
            overrides(json!({
                "iroriLudusaviTitle": "Hades",
                "winePrefix": "/home/deck/pfx",
                "targetExe": "/home/deck/Hades.exe"
            })),
        )]);

        let a_merged = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&a_local),
            &[],
            "dev-a",
            1000,
            0,
            true,
        );
        let b_merged = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&b_local),
            &[&a_merged.registers],
            "dev-b",
            1005,
            0,
            true,
        );
        assert!(b_merged.conflicts.is_empty());
        // Local-only keys must never enter sync registers.
        let game_regs = &b_merged.registers["gog:hades"];
        assert!(!game_regs.contains_key("winePrefix"));
        assert!(!game_regs.contains_key("beforeLaunchScriptPath"));
        assert!(!game_regs.contains_key("targetExe"));

        let applied = compute_applied_game_settings(&b_merged.registers, &b_local, |_| {
            GameSettings::default()
        });
        assert_eq!(applied.len(), 1);
        let next = &applied[0].next.0;
        assert_eq!(next.get("launcherArgs"), Some(&json!("-dx11")));
        assert_eq!(next.get("iroriLudusaviTitle"), Some(&json!("Hades")));
        assert_eq!(next.get("winePrefix"), Some(&json!("/home/deck/pfx")));
        assert_eq!(next.get("targetExe"), Some(&json!("/home/deck/Hades.exe")));
        assert!(!next.contains_key("beforeLaunchScriptPath"));
    }

    #[test]
    fn concurrent_edits_to_same_key_report_single_conflict_and_resets_propagate() {
        let id = GameId::new(Runner::Steam, "1145360");
        let a_local = BTreeMap::from([(id.clone(), overrides(json!({"launcherArgs": "-vulkan"})))]);
        let b_local = BTreeMap::from([(id.clone(), overrides(json!({"launcherArgs": "-dx12"})))]);

        let a = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&a_local),
            &[],
            "dev-a",
            2000,
            0,
            true,
        );
        let b = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&b_local),
            &[&a.registers],
            "dev-b",
            1000,
            0,
            true,
        );
        assert_eq!(b.conflicts.len(), 1);
        assert_eq!(b.conflicts[0].field, ConflictField::GameSetting);
        assert_eq!(b.conflicts[0].subject, "steam:1145360");
        assert_eq!(
            b.registers["steam:1145360"]["launcherArgs"].value,
            Some(json!("-vulkan"))
        );

        // Device B resets launcherArgs to default -> propagates as None.
        let b_reset = merge_game_settings(
            &b.registers,
            &BTreeMap::new(),
            &[],
            "dev-b",
            3000,
            b.clock,
            true,
        );
        let a_after = merge_game_settings(
            &a.registers,
            &portable_view(&a_local),
            &[&b_reset.registers],
            "dev-a",
            3001,
            a.clock,
            true,
        );
        let applied = compute_applied_game_settings(&a_after.registers, &a_local, |_| {
            GameSettings::default()
        });
        assert_eq!(applied.len(), 1);
        assert!(!applied[0].next.0.contains_key("launcherArgs"));
    }

    #[test]
    fn first_seed_uses_time_zero_and_rejects_malicious_or_mistyped_remote_values() {
        let id = GameId::new(Runner::Gog, "celeste");
        let a_local = BTreeMap::from([(id.clone(), overrides(json!({"launcherArgs": "-old"})))]);
        let b_local = BTreeMap::from([(id.clone(), overrides(json!({"launcherArgs": "-new"})))]);
        let b = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&b_local),
            &[],
            "dev-b",
            5000,
            0,
            true,
        );
        // Device A upgrades with seeded=false: its old local setting gets timestamp 0 so B wins.
        let a = merge_game_settings(
            &BTreeMap::new(),
            &portable_view(&a_local),
            &[&b.registers],
            "dev-a",
            9999,
            0,
            false,
        );
        assert_eq!(
            a.registers["gog:celeste"]["launcherArgs"].value,
            Some(json!("-new"))
        );

        // Inject a disallowed key and a mistyped value into a remote register: both ignored.
        let mut hostile = a.registers.clone();
        hostile.entry("gog:celeste".into()).or_default().insert(
            "beforeLaunchScriptPath".into(),
            irori_sync::Reg {
                value: Some(json!("/evil.sh")),
                at: 99999,
                by: "evil".into(),
                over: 0,
            },
        );
        hostile.entry("gog:celeste".into()).or_default().insert(
            "iroriLudusaviInterval".into(),
            irori_sync::Reg {
                value: Some(json!("not-a-number")),
                at: 99999,
                by: "evil".into(),
                over: 0,
            },
        );
        let applied =
            compute_applied_game_settings(&hostile, &BTreeMap::new(), |_| GameSettings::default());
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].next.0.get("launcherArgs"), Some(&json!("-new")));
        assert!(!applied[0].next.0.contains_key("beforeLaunchScriptPath"));
        assert!(!applied[0].next.0.contains_key("iroriLudusaviInterval"));
    }
}
