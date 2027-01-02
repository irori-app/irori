//! Multi-source achievement reading (`get_set`), per-extension isolated sets
//! (`set_set`), and monotonic live unlocks (`update_live`) with 10/min cap.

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

use super::batch_undo::{ExtensionUndoLedger, UndoKind};
use super::query::resolve_visible_game;
use super::{ExtensionScopes, req_str, safe_text, strict_obj};

pub const MAX_ACHIEVEMENTS_PER_GAME: usize = 2_000;
pub const MAX_ACHIEVEMENT_GAMES_PER_BATCH: usize = 200;
pub const MAX_LIVE_UPDATES_PER_CALL: usize = 200;
pub const MAX_LIVE_UNLOCK_NOTICES_PER_MIN: usize = 10;
const FUTURE_LEEWAY_SECS: i64 = 86_400;

static LIVE_UNLOCK_RATE: Lazy<Mutex<BTreeMap<String, VecDeque<Instant>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

type ExtAchievementsMap = BTreeMap<String, Vec<ExtAchievementDef>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AchievementProgressInput {
    pub current: u64,
    pub max: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ExtAchievementDef {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub unlocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlocked_at: Option<String>,
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<AchievementProgressInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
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

fn store_path(ext_id: &str) -> PathBuf {
    Paths::get()
        .state_dir()
        .join("ext-achievements")
        .join(format!("{}.json", sanitize(ext_id)))
}

pub(crate) fn restore_ext_sets(
    ext_id: &str,
    before: BTreeMap<String, Option<Vec<ExtAchievementDef>>>,
) -> Result<()> {
    let path = store_path(ext_id);
    let mut games: ExtAchievementsMap = json_store::read(&path)?.unwrap_or_default();
    for (k, prev) in before {
        if let Some(s) = prev {
            games.insert(k, s);
        } else {
            games.remove(&k);
        }
    }
    json_store::write(&path, &games)
}

#[cfg(test)]
pub(crate) fn remove_ext_sets(ext_id: &str) -> Result<bool> {
    let p = store_path(ext_id);
    if p.is_file() {
        std::fs::remove_file(&p)?;
        return Ok(true);
    }
    Ok(false)
}

fn imported_json(ext_id: &str, key: &str) -> Option<Value> {
    let games = json_store::read::<ExtAchievementsMap>(&store_path(ext_id)).ok()??;
    let list = games.get(key)?;
    Some(json!({
        "source": "imported", "owner": ext_id, "total": list.len(),
        "unlocked": list.iter().filter(|a| a.unlocked).count(), "achievements": list
    }))
}

pub fn get_set(
    snapshot: &AchievementIndex,
    ext_id: &str,
    key: &str,
    source: Option<&str>,
) -> Value {
    let src = source.unwrap_or("primary");
    if src == "imported" || src == ext_id {
        return imported_json(ext_id, key).unwrap_or_else(
            || json!({ "source": src, "total": 0, "unlocked": 0, "achievements": [] }),
        );
    }
    if let Some(game) = snapshot.games.get(key) {
        let rows = if game.history.is_empty() {
            &game.recent
        } else {
            &game.history
        };
        let items: Vec<Value> = rows
            .iter()
            .map(|u| json!({ "id": safe_text(&u.id, 256), "name": safe_text(&u.name, 128), "unlocked": true, "unlocked_at": safe_text(&u.at, 40) }))
            .collect();
        return json!({ "source": if src == "local" { "local" } else { "primary" }, "total": game.total, "unlocked": game.unlocked, "achievements": items });
    }
    if src == "primary"
        && let Some(v) = imported_json(ext_id, key)
    {
        return v;
    }
    json!({ "source": src, "total": 0, "unlocked": 0, "achievements": [] })
}

fn check_ts_prog(
    unlocked: bool,
    at: Option<&str>,
    prog: Option<&AchievementProgressInput>,
    max_stamp: i64,
) -> Result<()> {
    if let Some(p) = prog {
        ensure!(p.max >= 1 && p.current <= p.max, "invalid progress");
    }
    if let Some(s) = at {
        ensure!(unlocked, "unlocked_at requires unlocked = true");
        let ts = parse_rfc3339(s).context("invalid unlocked_at")?;
        ensure!(ts >= 0 && ts <= max_stamp, "unlocked_at out of range");
    }
    Ok(())
}

pub(crate) fn set_set(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let m = strict_obj(&params, &["label", "key", "achievements", "items", "games"])?;
    let label_opt = m.get("label").and_then(Value::as_str).map(str::to_owned);
    let items: Vec<(String, Vec<ExtAchievementDef>)> = if let Some(arr) = m
        .get("items")
        .or_else(|| m.get("games"))
        .and_then(Value::as_array)
    {
        arr.iter()
            .map(|it| -> Result<_> {
                let o = strict_obj(it, &["key", "achievements"])?;
                Ok((
                    req_str(o, "key")?.to_owned(),
                    serde_json::from_value(
                        o.get("achievements")
                            .cloned()
                            .context("missing achievements")?,
                    )?,
                ))
            })
            .collect::<Result<_>>()?
    } else {
        vec![(
            req_str(m, "key")?.to_owned(),
            serde_json::from_value(
                m.get("achievements")
                    .cloned()
                    .context("missing achievements")?,
            )?,
        )]
    };
    ensure!(
        (1..=MAX_ACHIEVEMENT_GAMES_PER_BATCH).contains(&items.len()),
        "set_set requires 1..=200 games"
    );
    let (snap, max_stamp) = (
        userdata.snapshot(),
        (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS),
    );

    for (key, list) in &items {
        resolve_visible_game(lib, &snap, key, scopes)?;
        ensure!(
            list.len() <= MAX_ACHIEVEMENTS_PER_GAME,
            "exceeds {MAX_ACHIEVEMENTS_PER_GAME} achievements"
        );
        let mut seen = BTreeSet::new();
        for a in list {
            ensure!(
                (1..=96).contains(&a.id.len())
                    && a.id.bytes().all(
                        |b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')
                    )
                    && !a.name.trim().is_empty()
                    && a.name.chars().count() <= 128
                    && !a.name.chars().any(char::is_control)
                    && a.description.as_deref().is_none_or(
                        |d| d.chars().count() <= 512 && !d.chars().any(char::is_control)
                    )
                    && a.rarity
                        .is_none_or(|r| r.is_finite() && (0.0..=100.0).contains(&r))
                    && seen.insert(a.id.to_ascii_lowercase()),
                "invalid or duplicate achievement '{}'",
                a.id
            );
            check_ts_prog(
                a.unlocked,
                a.unlocked_at.as_deref(),
                a.progress.as_ref(),
                max_stamp,
            )?;
        }
    }
    let path = store_path(ext_id);
    let mut games: ExtAchievementsMap = json_store::read(&path)?.unwrap_or_default();
    let (mut before, count) = (BTreeMap::new(), items.len());
    for (key, list) in items {
        before.insert(key.clone(), games.get(&key).cloned());
        if list.is_empty() {
            games.remove(&key);
        } else {
            games.insert(key, list);
        }
    }
    json_store::write(&path, &games)?;
    let lbl = label_opt.unwrap_or_else(|| format!("Import achievements ({count} games)"));
    let undo_id = ExtensionUndoLedger::push(ext_id, lbl, UndoKind::AchievementsSet { before })?;
    Ok(json!({ "updated": count, "undo_id": undo_id }))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct LiveUpdateRow {
    id: String,
    unlocked: Option<bool>,
    unlocked_at: Option<String>,
    progress: Option<AchievementProgressInput>,
}

pub(crate) struct LiveUnlockOutcome {
    pub id: GameId,
    pub freshly_unlocked: Vec<Achievement>,
    pub announced: Vec<Achievement>,
    pub updated_count: usize,
    pub rate_limited: bool,
}

pub(crate) fn update_live(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: ExtensionScopes,
    params: Value,
) -> Result<LiveUnlockOutcome> {
    let m = strict_obj(&params, &["key", "updates"])?;
    let key = req_str(m, "key")?;
    let updates: Vec<LiveUpdateRow> =
        serde_json::from_value(m.get("updates").cloned().context("missing updates")?)?;
    ensure!(
        (1..=MAX_LIVE_UPDATES_PER_CALL).contains(&updates.len()),
        "update_live requires 1..=200 updates"
    );
    let (game_id, _) = resolve_visible_game(lib, &userdata.snapshot(), key, scopes)?;
    let path = store_path(ext_id);
    let mut games: ExtAchievementsMap = json_store::read(&path)?.unwrap_or_default();
    let list = games
        .get_mut(key)
        .context("no imported achievements for this game")?;
    let max_stamp = (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS);
    for row in &updates {
        check_ts_prog(
            row.unlocked == Some(true),
            row.unlocked_at.as_deref(),
            row.progress.as_ref(),
            max_stamp,
        )?;
        let ex = list
            .iter()
            .find(|a| a.id == row.id)
            .with_context(|| format!("unknown achievement '{}'", row.id))?;
        ensure!(
            !(ex.unlocked && row.unlocked == Some(false)),
            "cannot revoke unlocked achievement"
        );
    }
    let now_iso = irori_core::util::now_rfc3339();
    let (mut freshly_unlocked, mut updated_count) = (Vec::new(), 0usize);
    for row in updates {
        let Some(e) = list.iter_mut().find(|a| a.id == row.id) else {
            continue;
        };
        let mut changed = false;
        if let Some(prog) = row.progress
            && e.progress.as_ref() != Some(&prog)
        {
            e.progress = Some(prog);
            changed = true;
        }
        if row.unlocked == Some(true) && !e.unlocked {
            e.unlocked = true;
            e.unlocked_at = Some(row.unlocked_at.unwrap_or_else(|| now_iso.clone()));
            freshly_unlocked.push(e.to_core());
            changed = true;
        }
        if changed {
            updated_count += 1;
        }
    }
    if updated_count > 0 {
        json_store::write(&path, &games)?;
    }
    let (announced, rate_limited) = apply_rate_cap(ext_id, &freshly_unlocked);
    Ok(LiveUnlockOutcome {
        id: game_id,
        freshly_unlocked,
        announced,
        updated_count,
        rate_limited,
    })
}

fn apply_rate_cap(ext_id: &str, fresh: &[Achievement]) -> (Vec<Achievement>, bool) {
    if fresh.is_empty() {
        return (Vec::new(), false);
    }
    let now = Instant::now();
    let mut map = LIVE_UNLOCK_RATE.lock();
    let w = map.entry(ext_id.to_owned()).or_default();
    while w
        .front()
        .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(60))
    {
        w.pop_front();
    }
    let (mut ann, mut limited) = (Vec::new(), false);
    for a in fresh {
        if w.len() >= MAX_LIVE_UNLOCK_NOTICES_PER_MIN {
            limited = true;
            break;
        }
        w.push_back(now);
        ann.push(a.clone());
    }
    (ann, limited)
}
