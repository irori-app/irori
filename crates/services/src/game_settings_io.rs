//! Per-game settings export, import, preview, and copy between games.
//!
//! Exports use the same JSON object shape for `game_settings` as one entry of
//! a full library backup, paired with [`BackupOrigin`] so the existing path
//! remapping and Wine-build matching work seamlessly across computers and
//! operating systems.

use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, GameInfo, HostPlatform, InstallPlatform, Runner, util};
use irori_core_io::json_store;
use irori_settings_schema::{
    GameSettings, GameSettingsOverrides, SettingSkipReason, SettingTransferTarget, SkippedSetting,
    filter_overrides_for_target,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Backend;
use crate::backup_paths::{
    self, BACKUP_VERSION, BackupOrigin, game_id, replace_missing_build_in_map,
};

/// Maximum size accepted when reading a standalone game-settings JSON file.
const MAX_GAME_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

/// Marks a standalone per-game settings export file.
pub const GAME_SETTINGS_FORMAT: &str = "irori-game-settings";
/// Newest per-game settings export layout supported by this version.
pub const GAME_SETTINGS_VERSION: u32 = 1;

/// Contents of a standalone per-game settings export file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettingsExport {
    pub format: String,
    pub version: u32,
    /// RFC 3339 timestamp when exported.
    pub created: String,
    pub irori_version: String,
    /// Folders on the originating computer, used for automatic path remapping.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<BackupOrigin>,
    /// Originating `GameId::key()`, used to keep game-instance keys on same-game restore.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_game: Option<String>,
    /// Originating game title for display in import previews.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_title: Option<String>,
    /// Sparse per-game overrides using the exact same shape as a `Backup::game_settings` entry.
    pub game_settings: Map<String, Value>,
    /// True when keyed lists (`enviromentOptions`, `wrapperOptions`, `iroriLaunchPrograms`)
    /// hold only the game's own entries rather than whole lists.
    pub merged_lists: bool,
}

/// One setting field that will change on a target game.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingChange {
    pub key: String,
    pub before: Value,
    pub after: Value,
}

/// Computed import or copy preview for one target game.
#[derive(Debug, Clone, PartialEq)]
pub struct GameSettingsImportPlan {
    pub game_id: GameId,
    pub title: String,
    pub changes: Vec<SettingChange>,
    pub skipped: Vec<SkippedSetting>,
    /// Number of compatible incoming keys whose effective value already matched.
    pub unchanged: usize,
    /// Matched local Wine build name when the exported build path did not exist here.
    pub wine_build_matched: Option<String>,
    /// Resulting overrides map ready to persist when the user confirms.
    pub next_overrides: GameSettingsOverrides,
}

/// Snapshot of previous per-game overrides for 1-click Undo after import or copy.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameSettingsUndoSnapshot {
    pub entries: Vec<(GameId, GameSettingsOverrides)>,
}

/// Outcome of applying one or more [`GameSettingsImportPlan`]s.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameSettingsImportSummary {
    pub updated_games: usize,
    pub changed_fields: usize,
    pub skipped_fields: usize,
    pub undo: GameSettingsUndoSnapshot,
}

/// One game available as a source for "Copy settings from…".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopySourceGame {
    pub id: GameId,
    pub title: String,
    pub override_count: usize,
}

/// Whether `game` runs through Wine/Proton on `host`.
fn game_uses_wine(game: &GameInfo, host: HostPlatform) -> bool {
    if matches!(game.runner(), Runner::Steam | Runner::Emulation) || game.browser_url.is_some() {
        return false;
    }
    let platform = game.installed_platform().unwrap_or_else(|| {
        if game.platforms.contains(&InstallPlatform::Windows) || game.platforms.is_empty() {
            InstallPlatform::Windows
        } else if game.platforms.contains(&host.native()) {
            host.native()
        } else {
            game.platforms
                .first()
                .copied()
                .unwrap_or(InstallPlatform::Windows)
        }
    });
    host.needs_wine(platform)
}

/// Parse a per-game settings JSON document. Accepts:
/// 1. Native `irori-game-settings` export files.
/// 2. Full `irori-backup` files containing exactly one `game_settings` entry.
/// 3. Raw `GameSettingsOverrides` JSON objects (such as a `GamesConfig/<id>.json` file).
pub(crate) fn parse_game_settings_json(text: &str) -> Result<GameSettingsExport> {
    let raw: Value = json_store::from_str(text).context("This file is not valid JSON")?;
    let Some(obj) = raw.as_object() else {
        bail!("This file does not contain game settings");
    };
    if let Some(format) = obj.get("format").and_then(Value::as_str) {
        if format == GAME_SETTINGS_FORMAT {
            let export: GameSettingsExport = serde_json::from_value(raw)
                .context("This file is not a valid Irori game settings export")?;
            if export.version > GAME_SETTINGS_VERSION {
                bail!("This settings file was made by a newer Irori; update Irori to import it");
            }
            return Ok(export);
        }
        if format == "irori-backup" {
            #[derive(Default, Deserialize)]
            #[serde(default)]
            struct BackupInstallTitle {
                game: String,
                title: String,
            }
            #[derive(Default, Deserialize)]
            #[serde(default)]
            struct BackupSettingsHeader {
                version: u32,
                created: String,
                irori_version: String,
                origin: Option<BackupOrigin>,
                game_settings: std::collections::BTreeMap<String, Value>,
                installs: Vec<BackupInstallTitle>,
                merged_lists: bool,
            }
            let backup: BackupSettingsHeader =
                serde_json::from_value(raw).context("This file is not a valid Irori backup")?;
            if backup.version > BACKUP_VERSION {
                bail!("This backup was made by a newer Irori; update Irori to import it");
            }
            if backup.game_settings.is_empty() {
                bail!("This backup file does not contain any per-game settings");
            }
            if backup.game_settings.len() > 1 {
                bail!(
                    "This file is a full library backup with multiple games; restore it from Settings -> Saves & backup"
                );
            }
            if let Some((key, Value::Object(map))) = backup.game_settings.into_iter().next() {
                let source_title = backup
                    .installs
                    .iter()
                    .find(|i| i.game == key)
                    .map(|i| i.title.clone());
                return Ok(GameSettingsExport {
                    format: GAME_SETTINGS_FORMAT.into(),
                    version: GAME_SETTINGS_VERSION,
                    created: backup.created,
                    irori_version: backup.irori_version,
                    origin: backup.origin,
                    source_game: Some(key),
                    source_title,
                    game_settings: map,
                    merged_lists: backup.merged_lists,
                });
            }
            bail!("This backup file does not contain valid per-game settings");
        }
        bail!("This file is not an Irori game settings export");
    }

    // Bare `GameSettingsOverrides` object: verify at least one key is a known
    // `GameSettings` field so arbitrary JSON objects are rejected cleanly.
    let known_keys = known_game_setting_keys();
    let normalized = GameSettingsOverrides::from(obj.clone());
    if !normalized.0.is_empty() && !normalized.0.keys().any(|k| known_keys.contains(k.as_str())) {
        bail!("This JSON file does not contain recognized Irori game settings");
    }
    Ok(GameSettingsExport {
        format: GAME_SETTINGS_FORMAT.into(),
        version: GAME_SETTINGS_VERSION,
        created: String::new(),
        irori_version: String::new(),
        origin: None,
        source_game: None,
        source_title: None,
        game_settings: normalized.0,
        merged_lists: true,
    })
}

fn known_game_setting_keys() -> std::collections::HashSet<String> {
    serde_json::to_value(GameSettings::default())
        .ok()
        .and_then(|v| v.as_object().cloned())
        .map(|m| m.into_iter().map(|(k, _)| k).collect())
        .unwrap_or_default()
}

/// Inputs for building a deterministic import plan offline.
pub(crate) struct ImportPlanInput<'a> {
    pub target_id: &'a GameId,
    pub target_title: &'a str,
    pub target_info: SettingTransferTarget,
    pub defaults: &'a GameSettings,
    pub current_overrides: &'a GameSettingsOverrides,
    pub export: &'a GameSettingsExport,
    pub here: &'a BackupOrigin,
    pub builds: &'a [irori_runtime::DiscoveredWine],
    pub windows_host: bool,
}

/// Build an import plan for one target game without touching disk or mutating state.
pub(crate) fn build_import_plan(input: ImportPlanInput<'_>) -> GameSettingsImportPlan {
    let ImportPlanInput {
        target_id,
        target_title,
        target_info,
        defaults,
        current_overrides,
        export,
        here,
        builds,
        windows_host,
    } = input;
    // 1. Remap paths from the originating computer and drop foreign OS paths.
    let mut incoming_map = GameSettingsOverrides::from(export.game_settings.clone()).0;
    let remaps = export
        .origin
        .as_ref()
        .map(|origin| backup_paths::automatic_remaps(origin, here))
        .unwrap_or_default();
    if !remaps.is_empty() {
        for value in incoming_map.values_mut() {
            backup_paths::remap_value(value, &remaps, windows_host);
        }
    }
    let foreign_dropped = backup_paths::drop_foreign(&mut incoming_map, true, windows_host);

    // 2. Convert legacy whole-list backups if needed.
    let mut incoming_overrides = GameSettingsOverrides(incoming_map);
    if !export.merged_lists {
        crate::settings_migration::keep_whole_lists(&mut incoming_overrides, defaults);
    }

    // 3. Filter out fields that do not fit the target game before matching builds,
    //    so native/emulated targets never report a matched Wine build.
    let (mut filtered, mut skipped) = filter_overrides_for_target(&incoming_overrides, target_info);
    let wine_build_matched = if filtered.0.contains_key("wineVersion") {
        replace_missing_build_in_map(&mut filtered.0, builds)
    } else {
        None
    };
    for key in foreign_dropped {
        skipped.push(SkippedSetting {
            key,
            reason: SettingSkipReason::ForeignPath,
        });
    }
    irori_core::util::sort_by_key(&mut skipped, |s| s.key.clone());

    // 4. Validate each candidate key against `GameSettings` deserialization so a
    //    mistyped value cannot break `GameSettingsOverrides::apply()` for the whole game.
    let defaults_obj = serde_json::to_value(defaults)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    filtered.0.retain(|key, val| {
        let mut probe = defaults_obj.clone();
        probe.insert(key.clone(), val.clone());
        serde_json::from_value::<GameSettings>(Value::Object(probe)).is_ok()
    });

    // 5. Merge validated keys over current overrides and compute effective before/after diff.
    let before_effective = serde_json::to_value(current_overrides.apply(defaults))
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let mut candidate_overrides = current_overrides.clone();
    for (key, value) in &filtered.0 {
        candidate_overrides.0.insert(key.clone(), value.clone());
    }

    let after_effective = serde_json::to_value(candidate_overrides.apply(defaults))
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let mut changes = Vec::new();
    let mut unchanged = 0;
    let mut next_overrides = current_overrides.clone();
    for (key, value) in &filtered.0 {
        let before = before_effective.get(key).cloned().unwrap_or(Value::Null);
        let after = after_effective.get(key).cloned().unwrap_or(Value::Null);
        if before != after {
            changes.push(SettingChange {
                key: key.clone(),
                before,
                after,
            });
            next_overrides.0.insert(key.clone(), value.clone());
        } else {
            unchanged += 1;
        }
    }
    irori_core::util::sort_by_key(&mut changes, |c| c.key.clone());

    GameSettingsImportPlan {
        game_id: target_id.clone(),
        title: target_title.to_string(),
        changes,
        skipped,
        unchanged,
        wine_build_matched,
        next_overrides,
    }
}

impl Backend {
    /// Build a standalone export of one game's settings overrides.
    fn export_game_settings(&self, id: &GameId) -> GameSettingsExport {
        let overrides = self.settings.overrides(id);
        let title = self.game(id).map(|g| g.title.clone());
        GameSettingsExport {
            format: GAME_SETTINGS_FORMAT.into(),
            version: GAME_SETTINGS_VERSION,
            created: util::now_rfc3339(),
            irori_version: env!("CARGO_PKG_VERSION").into(),
            origin: Some(BackupOrigin::here()),
            source_game: Some(id.key()),
            source_title: title,
            game_settings: overrides.0,
            merged_lists: true,
        }
    }

    /// Write one game's settings overrides to `path` as pretty JSON.
    /// Returns how many custom setting keys were written.
    pub fn write_game_settings(&self, id: &GameId, path: &Path) -> Result<usize> {
        let export = self.export_game_settings(id);
        let count = export.game_settings.len();
        let text = serde_json::to_string_pretty(&export)?;
        json_store::write_bytes(path, text.as_bytes())
            .with_context(|| format!("Cannot write {}", path.display()))?;
        Ok(count)
    }

    /// Read and validate a per-game settings JSON file from disk.
    pub fn read_game_settings(path: &Path) -> Result<GameSettingsExport> {
        let file =
            std::fs::File::open(path).with_context(|| format!("Cannot read {}", path.display()))?;
        let mut buf = Vec::new();
        file.take(MAX_GAME_SETTINGS_BYTES + 1)
            .read_to_end(&mut buf)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        if buf.len() as u64 > MAX_GAME_SETTINGS_BYTES {
            bail!("This settings file is too large to be an Irori game settings export");
        }
        let text = String::from_utf8(buf).context("This file is not valid UTF-8 JSON")?;
        parse_game_settings_json(&text)
    }

    /// List library games that have custom per-game settings, sorted by title,
    /// excluding any game in `exclude`.
    pub fn copy_settings_sources(&self, exclude: &[GameId]) -> Vec<CopySourceGame> {
        let mut out: Vec<CopySourceGame> = self
            .library()
            .all_games()
            .filter(|g| !g.is_dlc)
            .filter(|g| !exclude.iter().any(|ex| ex == &g.id()))
            .filter_map(|g| {
                let id = g.id();
                let count = self.settings.overrides(&id).0.len();
                (count > 0).then(|| CopySourceGame {
                    id,
                    title: g.title.clone(),
                    override_count: count,
                })
            })
            .collect();
        irori_core::util::sort_by_key(&mut out, |g| g.title.to_lowercase());
        out
    }

    /// Preview applying `export` to each target game in `targets`.
    pub async fn plan_game_settings_import(
        &self,
        targets: &[GameId],
        export: &GameSettingsExport,
    ) -> Vec<GameSettingsImportPlan> {
        let builds = self.wine_builds().await;
        let here = BackupOrigin::here();
        let source_id = export.source_game.as_deref().and_then(game_id);
        let host = HostPlatform::current();
        let app = self.settings.app();
        targets
            .iter()
            .filter_map(|id| {
                let game = self.game(id)?;
                let mut defaults = app.game.clone();
                defaults.sandbox = app.store_sandbox_for(&id.runner);
                let current = self.settings.overrides(id);
                let target_info = SettingTransferTarget {
                    same_game: source_id.as_ref() == Some(id),
                    uses_wine: game_uses_wine(&game, host),
                    is_emulation: id.runner == Runner::Emulation,
                };
                Some(build_import_plan(ImportPlanInput {
                    target_id: id,
                    target_title: &game.title,
                    target_info,
                    defaults: &defaults,
                    current_overrides: &current,
                    export,
                    here: &here,
                    builds: &builds,
                    windows_host: cfg!(windows),
                }))
            })
            .collect()
    }

    /// Preview copying settings from `source` to each target game in `targets`.
    pub async fn plan_copy_game_settings(
        &self,
        source: &GameId,
        targets: &[GameId],
    ) -> Vec<GameSettingsImportPlan> {
        let export = self.export_game_settings(source);
        self.plan_game_settings_import(targets, &export).await
    }

    /// Apply computed import plans and return a summary with an Undo snapshot.
    pub fn apply_game_settings_plans(
        &self,
        plans: &[GameSettingsImportPlan],
    ) -> GameSettingsImportSummary {
        let mut summary = GameSettingsImportSummary::default();
        for plan in plans {
            summary.skipped_fields += plan.skipped.len();
            if plan.changes.is_empty() {
                continue;
            }
            let prev = self.settings.overrides(&plan.game_id);
            summary.undo.entries.push((plan.game_id.clone(), prev));
            self.settings
                .replace_overrides_silent(&plan.game_id, plan.next_overrides.clone());
            summary.updated_games += 1;
            summary.changed_fields += plan.changes.len();
        }
        summary
    }

    /// Restore per-game settings captured before an import or copy operation.
    pub fn restore_game_settings_undo(&self, snapshot: &GameSettingsUndoSnapshot) {
        for (id, prev) in &snapshot.entries {
            self.settings.replace_overrides_silent(id, prev.clone());
        }
    }
}

#[cfg(test)]
mod tests;
