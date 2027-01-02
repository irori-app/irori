//! Multi-source achievement reading (`host.achievements.get_set`),
//! per-extension isolated achievement sets (`host.achievements.set_set`), and
//! monotonic live unlocks (`host.achievements.update_live`) with 10/min rate cap.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use irori_core::util::{parse_rfc3339, unix_now};
use irori_core::{Achievement, GameId, Paths, paths::sanitize};
use irori_core_io::json_store;
use irori_file_achievements::index::AchievementIndex;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserDataService};

use super::batch_undo::{ExtensionUndoLedger, UndoKind, parse_game_id};
use super::query::visible_with_scopes;
use super::{ExtensionScopes, safe_text};

pub const MAX_ACHIEVEMENTS_PER_GAME: usize = 2_000;
pub const MAX_ACHIEVEMENT_GAMES_PER_BATCH: usize = 200;
pub const MAX_LIVE_UPDATES_PER_CALL: usize = 200;
pub const MAX_LIVE_UNLOCK_NOTICES_PER_MIN: usize = 10;
const FUTURE_LEEWAY_SECS: i64 = 86_400;

static LIVE_UNLOCK_RATE: Lazy<Mutex<BTreeMap<String, VecDeque<Instant>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AchievementProgressInput {
    pub current: u64,
    pub max: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExtAchievementDef {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub unlocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlocked_at: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<AchievementProgressInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl ExtAchievementDef {
    pub fn to_core(&self) -> Achievement {
        Achievement {
            id: self.id.clone(),
            key: self.id.clone(),
            visible: !self.hidden,
            name: self.name.clone(),
            description: self.description.clone().unwrap_or_default(),
            unlocked_at: self.unlocked_at.clone(),
            rarity: self.rarity.unwrap_or(0.0),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtGameAchievements {
    pub achievements: Vec<ExtAchievementDef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ExtAchievementsFile {
    #[serde(default)]
    games: BTreeMap<String, ExtGameAchievements>,
}

fn store_path(ext_id: &str) -> PathBuf {
    Paths::get()
        .state_dir()
        .join("ext-achievements")
        .join(format!("{}.json", sanitize(ext_id)))
}

/// Restore previous per-game sets during Undo.
pub(crate) fn restore_ext_sets(
    ext_id: &str,
    before: BTreeMap<String, Option<ExtGameAchievements>>,
) -> Result<()> {
    let path = store_path(ext_id);
    let mut file: ExtAchievementsFile = json_store::read(&path)?.unwrap_or_default();
    for (key, prev) in before {
        match prev {
            Some(set) => {
                file.games.insert(key, set);
            }
            None => {
                file.games.remove(&key);
            }
        }
    }
    json_store::write(&path, &file)
}

/// Remove all extension-imported achievement sets for `ext_id`.
#[cfg(test)]
pub(crate) fn remove_ext_sets(ext_id: &str) -> Result<bool> {
    let path = store_path(ext_id);
    if path.is_file() {
        std::fs::remove_file(&path)?;
        return Ok(true);
    }
    Ok(false)
}

/// Read cached saved achievements for `key` from `source` (`primary`, `local`,
/// `imported`, or a specific extension id) without triggering network calls.
pub fn get_set(
    snapshot: &AchievementIndex,
    ext_id: &str,
    key: &str,
    source: Option<&str>,
) -> Value {
    let src = source.unwrap_or("primary");
    if src == "imported" || src == ext_id {
        if let Ok(Some(file)) = json_store::read::<ExtAchievementsFile>(&store_path(ext_id))
            && let Some(set) = file.games.get(key)
        {
            let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
            return json!({
                "source": "imported",
                "owner": ext_id,
                "total": set.achievements.len(),
                "unlocked": unlocked,
                "achievements": set.achievements,
            });
        }
        return json!({
            "source": src,
            "total": 0,
            "unlocked": 0,
            "achievements": [],
        });
    }

    if let Some(game) = snapshot.games.get(key) {
        let rows = if game.history.is_empty() {
            &game.recent
        } else {
            &game.history
        };
        let items: Vec<Value> = rows
            .iter()
            .map(|u| {
                json!({
                    "id": safe_text(&u.id, 256),
                    "name": safe_text(&u.name, 128),
                    "unlocked": true,
                    "unlocked_at": safe_text(&u.at, 40),
                })
            })
            .collect();
        return json!({
            "source": if src == "local" { "local" } else { "primary" },
            "total": game.total,
            "unlocked": game.unlocked,
            "achievements": items,
        });
    }

    // Fallback to extension-imported set when game has no native achievements.
    if src == "primary"
        && let Ok(Some(file)) = json_store::read::<ExtAchievementsFile>(&store_path(ext_id))
        && let Some(set) = file.games.get(key)
    {
        let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
        return json!({
            "source": "imported",
            "owner": ext_id,
            "total": set.achievements.len(),
            "unlocked": unlocked,
            "achievements": set.achievements,
        });
    }

    json!({
        "source": src,
        "total": 0,
        "unlocked": 0,
        "achievements": [],
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetAchievementsRequest {
    #[serde(default)]
    label: Option<String>,
    items: Vec<SetAchievementsItem>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetAchievementsItem {
    key: String,
    achievements: Vec<ExtAchievementDef>,
}

/// Replace/import complete achievement definitions isolated per `ext_id` (with undo).
/// An empty `achievements: []` removes this extension's imported set for that game.
pub(crate) fn set_set(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let req: SetAchievementsRequest = serde_json::from_value(params)?;
    ensure!(
        (1..=MAX_ACHIEVEMENT_GAMES_PER_BATCH).contains(&req.items.len()),
        "set_set requires 1..={MAX_ACHIEVEMENT_GAMES_PER_BATCH} games"
    );
    let user_snap = userdata.snapshot();
    let max_stamp = (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS);

    for item in &req.items {
        let id = parse_game_id(&item.key)?;
        let _game = lib
            .entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == item.key
                    && visible_with_scopes(g, &user_snap, scopes, lib.hidden_locked)
            })
            .context("unavailable game")?;
        ensure!(
            item.achievements.len() <= MAX_ACHIEVEMENTS_PER_GAME,
            "exceeds {MAX_ACHIEVEMENTS_PER_GAME} achievements for '{}'",
            item.key
        );
        let mut seen = BTreeSet::new();
        for a in &item.achievements {
            validate_achievement_def(a, max_stamp)?;
            ensure!(
                seen.insert(a.id.to_ascii_lowercase()),
                "duplicate achievement id '{}'",
                a.id
            );
        }
    }

    let path = store_path(ext_id);
    let mut file: ExtAchievementsFile = json_store::read(&path)?.unwrap_or_default();
    let mut before: BTreeMap<String, Option<ExtGameAchievements>> = BTreeMap::new();
    let mut updated_games = 0usize;

    for item in req.items {
        before.insert(item.key.clone(), file.games.get(&item.key).cloned());
        if item.achievements.is_empty() {
            file.games.remove(&item.key);
        } else {
            file.games.insert(
                item.key,
                ExtGameAchievements {
                    achievements: item.achievements,
                },
            );
        }
        updated_games += 1;
    }

    json_store::write(&path, &file)?;
    let label = req
        .label
        .unwrap_or_else(|| format!("Import achievements ({updated_games} games)"));
    let undo_id = ExtensionUndoLedger::push(ext_id, label, UndoKind::AchievementsSet { before })?;
    Ok(json!({ "updated": updated_games, "undo_id": undo_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateLiveRequest {
    key: String,
    updates: Vec<LiveUpdateRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LiveUpdateRow {
    id: String,
    #[serde(default)]
    unlocked: Option<bool>,
    #[serde(default)]
    unlocked_at: Option<String>,
    #[serde(default)]
    progress: Option<AchievementProgressInput>,
}

/// Outcome of `host.achievements.update_live` passed back to `crates/services`
/// for live overlay announcements (`AchievementStore::live` + `Event::AchievementsUnlocked`).
pub(crate) struct LiveUnlockOutcome {
    pub id: GameId,
    pub freshly_unlocked: Vec<Achievement>,
    pub announced: Vec<Achievement>,
    pub updated_count: usize,
    pub rate_limited: bool,
}

/// Apply monotonic live progress/unlock updates to this extension's own imported
/// achievement set, enforcing the 10/min announcement cap.
pub(crate) fn update_live(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    params: Value,
) -> Result<LiveUnlockOutcome> {
    let req: UpdateLiveRequest = serde_json::from_value(params)?;
    ensure!(
        (1..=MAX_LIVE_UPDATES_PER_CALL).contains(&req.updates.len()),
        "update_live requires 1..={MAX_LIVE_UPDATES_PER_CALL} updates"
    );
    let game_id = parse_game_id(&req.key)?;
    let user_snap = userdata.snapshot();
    let _game = lib
        .entry_of(&game_id)
        .filter(|g| {
            g.key_str().as_str() == req.key
                && visible_with_scopes(g, &user_snap, scopes, lib.hidden_locked)
        })
        .context("unavailable game")?;

    let path = store_path(ext_id);
    let mut file: ExtAchievementsFile = json_store::read(&path)?.unwrap_or_default();
    let set = file
        .games
        .get_mut(&req.key)
        .context("no imported achievements for this game from this extension")?;

    let max_stamp = (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS);
    // Validate all rows atomically before mutating.
    for row in &req.updates {
        if let Some(p) = &row.progress {
            ensure!(
                p.max >= 1 && p.current <= p.max,
                "progress requires max >= 1 and current <= max"
            );
        }
        if let Some(at) = &row.unlocked_at {
            ensure!(
                row.unlocked == Some(true),
                "unlocked_at is only allowed when unlocked is true"
            );
            let ts = parse_rfc3339(at).context("invalid unlocked_at timestamp")?;
            ensure!(ts >= 0 && ts <= max_stamp, "unlocked_at out of range");
        }
        let existing = set
            .achievements
            .iter()
            .find(|a| a.id == row.id)
            .with_context(|| format!("unknown achievement id '{}'", row.id))?;
        if existing.unlocked && row.unlocked == Some(false) {
            anyhow::bail!("cannot revoke already-unlocked achievement '{}'", row.id);
        }
    }

    let now_iso = irori_core::util::now_rfc3339();
    let mut freshly_unlocked = Vec::new();
    let mut updated_count = 0usize;
    for row in req.updates {
        let Some(entry) = set.achievements.iter_mut().find(|a| a.id == row.id) else {
            continue;
        };
        let mut changed = false;
        if let Some(prog) = row.progress
            && entry.progress.as_ref() != Some(&prog)
        {
            entry.progress = Some(prog);
            changed = true;
        }
        if row.unlocked == Some(true) && !entry.unlocked {
            entry.unlocked = true;
            entry.unlocked_at = Some(row.unlocked_at.unwrap_or_else(|| now_iso.clone()));
            freshly_unlocked.push(entry.to_core());
            changed = true;
        }
        if changed {
            updated_count += 1;
        }
    }

    if updated_count > 0 {
        json_store::write(&path, &file)?;
    }

    let (announced, rate_limited) = apply_announce_rate_cap(ext_id, &freshly_unlocked);
    Ok(LiveUnlockOutcome {
        id: game_id,
        freshly_unlocked,
        announced,
        updated_count,
        rate_limited,
    })
}

fn apply_announce_rate_cap(ext_id: &str, fresh: &[Achievement]) -> (Vec<Achievement>, bool) {
    if fresh.is_empty() {
        return (Vec::new(), false);
    }
    let now = Instant::now();
    let mut map = LIVE_UNLOCK_RATE.lock();
    let window = map.entry(ext_id.to_owned()).or_default();
    while window
        .front()
        .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(60))
    {
        window.pop_front();
    }
    let mut announced = Vec::new();
    let mut limited = false;
    for ach in fresh {
        if window.len() >= MAX_LIVE_UNLOCK_NOTICES_PER_MIN {
            limited = true;
            break;
        }
        window.push_back(now);
        announced.push(ach.clone());
    }
    (announced, limited)
}

fn validate_achievement_def(a: &ExtAchievementDef, max_stamp: i64) -> Result<()> {
    ensure!(
        (1..=96).contains(&a.id.len())
            && a.id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')),
        "invalid achievement id '{}'",
        a.id
    );
    ensure!(
        !a.name.trim().is_empty()
            && a.name.chars().count() <= 128
            && !a.name.chars().any(char::is_control),
        "invalid achievement name"
    );
    if let Some(desc) = &a.description {
        ensure!(
            desc.chars().count() <= 512 && !desc.chars().any(char::is_control),
            "invalid achievement description"
        );
    }
    if let Some(at) = &a.unlocked_at {
        ensure!(a.unlocked, "unlocked_at requires unlocked = true");
        let ts = parse_rfc3339(at).context("invalid unlocked_at timestamp")?;
        ensure!(ts >= 0 && ts <= max_stamp, "unlocked_at out of range");
    }
    if let Some(p) = &a.progress {
        ensure!(
            p.max >= 1 && p.current <= p.max,
            "progress requires max >= 1 and current <= max"
        );
    }
    if let Some(r) = a.rarity {
        ensure!(
            r.is_finite() && (0.0..=100.0).contains(&r),
            "rarity must be 0..=100"
        );
    }
    Ok(())
}
