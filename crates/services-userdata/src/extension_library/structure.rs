//! Library structure CRUD (`categories.{create,rename,delete}`,
//! `smart_categories.{list,create,delete}`, `statuses.{list,create}`) and
//! batch session import (`sessions.add_batch`) with overlap deduplication and undo.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use irori_core::Paths;
use irori_core::game::PlaytimeRecord;
use irori_core::util::{parse_rfc3339, unix_now};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::play_status::PlayStatus;
use crate::smart_categories::{CategoryLook, Condition, Match, SmartCategory};
use crate::{LibrarySnapshot, Session, UserDataService};

use super::batch_undo::{ExtensionUndoLedger, UndoKind, parse_game_id, valid_cat_name};
use super::query::visible_with_scopes;
use super::{ExtensionScopes, safe_text};

const MAX_SMART_CONDITIONS: usize = 50;
const MAX_SMART_RULE_DEPTH: usize = 6;
const MAX_SMART_IN_VALUES: usize = 100;
const MAX_BATCH_SESSION_GAMES: usize = 200;
const MAX_SESSIONS_PER_GAME: usize = 5_000;
const MAX_SESSIONS_PER_CALL: usize = 100_000;
const MAX_SESSION_SECS: u64 = 7 * 86_400; // 7 days
const MAX_PLAYTIME_MINS: u64 = 10_000_000;
const FUTURE_LEEWAY_SECS: i64 = 86_400; // 24h
const OVERLAP_TOLERANCE_SECS: i64 = 60;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryCreateInput {
    name: String,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    pinned: bool,
}

pub(crate) fn create_category(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let input: CategoryCreateInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&input.name), "invalid category name");
    let lower = input.name.to_lowercase();
    let mut created = false;
    userdata.update_if(None, |data| {
        if data.categories.len() >= 256
            || data.categories.keys().any(|k| k.to_lowercase() == lower)
            || data
                .smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == lower)
        {
            return false;
        }
        data.categories.insert(input.name.clone(), BTreeSet::new());
        let look = CategoryLook {
            pinned: input.pinned,
            colour: input.colour.clone(),
            icon: input.icon.clone(),
            ..Default::default()
        };
        if !look.is_empty() {
            data.category_looks.insert(input.name.clone(), look);
        }
        created = true;
        true
    });
    let undo_id = if created {
        Some(ExtensionUndoLedger::push(
            ext_id,
            format!("Create category '{}'", input.name),
            UndoKind::CategoryCreate {
                name: input.name.clone(),
            },
        )?)
    } else {
        None
    };
    Ok(json!({ "created": created, "name": input.name, "undo_id": undo_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryRenameInput {
    from: String,
    to: String,
}

pub(crate) fn rename_category(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let input: CategoryRenameInput = serde_json::from_value(params)?;
    ensure!(
        valid_cat_name(&input.from) && valid_cat_name(&input.to),
        "invalid category name"
    );
    let to_lower = input.to.to_lowercase();
    let mut renamed = false;
    userdata.update_if(None, |data| {
        if !data.categories.contains_key(&input.from)
            || data
                .categories
                .keys()
                .any(|k| k != &input.from && k.to_lowercase() == to_lower)
        {
            return false;
        }
        if let Some(members) = data.categories.remove(&input.from) {
            data.categories.insert(input.to.clone(), members);
            if let Some(look) = data.category_looks.remove(&input.from) {
                data.category_looks.insert(input.to.clone(), look);
            }
            renamed = true;
        }
        renamed
    });
    let undo_id = if renamed {
        Some(ExtensionUndoLedger::push(
            ext_id,
            format!("Rename category '{}' -> '{}'", input.from, input.to),
            UndoKind::CategoryRename {
                from: input.from,
                to: input.to,
            },
        )?)
    } else {
        None
    };
    Ok(json!({ "renamed": renamed, "undo_id": undo_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryDeleteInput {
    name: String,
}

pub(crate) fn delete_category(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let input: CategoryDeleteInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&input.name), "invalid category name");
    let mut removed: Option<(BTreeSet<String>, Option<CategoryLook>)> = None;
    userdata.update_if(None, |data| {
        if let Some(members) = data.categories.remove(&input.name) {
            let look = data.category_looks.remove(&input.name);
            removed = Some((members, look));
            true
        } else {
            false
        }
    });
    let undo_id = if let Some((members, look)) = removed {
        Some(ExtensionUndoLedger::push(
            ext_id,
            format!("Delete category '{}'", input.name),
            UndoKind::CategoryDelete {
                name: input.name,
                members,
                look,
            },
        )?)
    } else {
        None
    };
    Ok(json!({ "deleted": undo_id.is_some(), "undo_id": undo_id }))
}

pub(crate) fn list_smart_categories(userdata: &UserDataService) -> Value {
    let user = userdata.snapshot();
    let items: Vec<Value> = user
        .smart_categories
        .iter()
        .map(|(id, cat)| {
            json!({
                "id": id,
                "name": safe_text(&cat.name, 64),
                "match": cat.matching,
                "rules": cat.rules,
                "leave_out": cat.leave_out,
                "pinned": cat.look.pinned,
                "colour": cat.look.colour,
                "icon": cat.look.icon,
                "created_by_ext": cat.extra.get("created_by_ext"),
            })
        })
        .collect();
    json!({ "total": items.len(), "items": items })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmartCategoryCreateInput {
    name: String,
    #[serde(default, rename = "match")]
    matching: Match,
    #[serde(default)]
    rules: Vec<Value>,
    #[serde(default)]
    leave_out: Vec<Value>,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    pinned: bool,
}

pub(crate) fn create_smart_category(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let input: SmartCategoryCreateInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&input.name), "invalid smart category name");
    let total_rules = input.rules.len().saturating_add(input.leave_out.len());
    ensure!(
        total_rules <= MAX_SMART_CONDITIONS,
        "smart category exceeds {MAX_SMART_CONDITIONS} conditions"
    );
    for raw in input.rules.iter().chain(&input.leave_out) {
        validate_rule_json(raw, 1)?;
    }
    let rules: Vec<Condition> = input
        .rules
        .into_iter()
        .map(serde_json::from_value)
        .collect::<std::result::Result<_, _>>()
        .context("invalid smart category rule")?;
    let leave_out: Vec<Condition> = input
        .leave_out
        .into_iter()
        .map(serde_json::from_value)
        .collect::<std::result::Result<_, _>>()
        .context("invalid smart category leave_out rule")?;
    ensure!(
        rules
            .iter()
            .chain(&leave_out)
            .all(|c| c.rule.is_some() && c.extra.is_empty()),
        "smart category rule contains unknown fields or unsupported rule kind"
    );

    let rule_list: Vec<crate::smart_categories::Rule> =
        rules.into_iter().filter_map(|c| c.rule).collect();
    let leave_list: Vec<crate::smart_categories::Rule> =
        leave_out.into_iter().filter_map(|c| c.rule).collect();
    let id = format!(
        "ext-{}-{}",
        irori_core::paths::sanitize(ext_id),
        uuid::Uuid::new_v4().simple()
    );
    let mut cat = SmartCategory::new(&input.name, input.matching, rule_list, leave_list);
    cat.look = CategoryLook {
        pinned: input.pinned,
        colour: input.colour,
        icon: input.icon,
        ..Default::default()
    };
    cat.extra
        .insert("created_by_ext".into(), Value::String(ext_id.to_owned()));

    let mut inserted = false;
    let lower = input.name.to_lowercase();
    userdata.update_if(None, |data| {
        if data.smart_categories.len() >= 128
            || data
                .smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == lower)
        {
            return false;
        }
        data.smart_categories.insert(id.clone(), cat.clone());
        inserted = true;
        true
    });
    ensure!(inserted, "smart category already exists or limit reached");
    let undo_id = ExtensionUndoLedger::push(
        ext_id,
        format!("Create smart category '{}'", input.name),
        UndoKind::SmartCategoryCreate { id: id.clone() },
    )?;
    Ok(json!({ "id": id, "name": input.name, "undo_id": undo_id }))
}

fn validate_rule_json(v: &Value, depth: usize) -> Result<()> {
    ensure!(
        depth <= MAX_SMART_RULE_DEPTH,
        "smart category rule depth exceeds {MAX_SMART_RULE_DEPTH}"
    );
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                if (k == "in" || k == "values")
                    && let Some(arr) = val.as_array()
                {
                    ensure!(
                        arr.len() <= MAX_SMART_IN_VALUES,
                        "smart category 'in' list exceeds {MAX_SMART_IN_VALUES} values"
                    );
                }
                validate_rule_json(val, depth + 1)?;
            }
        }
        Value::Array(arr) => {
            ensure!(
                arr.len() <= MAX_SMART_IN_VALUES,
                "smart category array exceeds {MAX_SMART_IN_VALUES} items"
            );
            for item in arr {
                validate_rule_json(item, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmartCategoryDeleteInput {
    id: String,
}

pub(crate) fn delete_smart_category(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let input: SmartCategoryDeleteInput = serde_json::from_value(params)?;
    let mut removed: Option<SmartCategory> = None;
    let mut owned = false;
    userdata.update_if(None, |data| {
        let Some(existing) = data.smart_categories.get(&input.id) else {
            return false;
        };
        if existing.extra.get("created_by_ext").and_then(Value::as_str) != Some(ext_id) {
            return false;
        }
        owned = true;
        removed = data.smart_categories.remove(&input.id);
        removed.is_some()
    });
    ensure!(
        owned,
        "smart category does not exist or is not owned by this extension"
    );
    let undo_id = if let Some(category) = removed {
        Some(ExtensionUndoLedger::push(
            ext_id,
            format!("Delete smart category '{}'", category.name),
            UndoKind::SmartCategoryDelete {
                id: input.id,
                category,
            },
        )?)
    } else {
        None
    };
    Ok(json!({ "deleted": undo_id.is_some(), "undo_id": undo_id }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomStatus {
    id: String,
    name: String,
    created_by_ext: String,
}

fn custom_statuses_path() -> PathBuf {
    Paths::get().state_dir().join("ext-statuses.json")
}

pub(crate) fn list_statuses() -> Result<Value> {
    let mut items: Vec<Value> = PlayStatus::ALL
        .iter()
        .map(|s| json!({ "id": s, "builtin": true }))
        .collect();
    let custom: Vec<CustomStatus> = json_store::read(&custom_statuses_path())?.unwrap_or_default();
    for c in custom {
        items.push(json!({
            "id": c.id,
            "name": c.name,
            "builtin": false,
            "created_by_ext": c.created_by_ext,
        }));
    }
    Ok(json!({ "items": items }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusCreateInput {
    name: String,
}

pub(crate) fn create_status(ext_id: &str, params: Value) -> Result<Value> {
    let input: StatusCreateInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&input.name), "invalid status name");
    let path = custom_statuses_path();
    let mut list: Vec<CustomStatus> = json_store::read(&path)?.unwrap_or_default();
    ensure!(list.len() < 32, "custom status limit (32) reached");
    let lower = input.name.to_lowercase();
    if let Some(existing) = list.iter().find(|s| s.name.to_lowercase() == lower) {
        return Ok(json!({ "created": false, "id": existing.id, "name": existing.name }));
    }
    let id = format!(
        "custom:{}",
        lower
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
    );
    list.push(CustomStatus {
        id: id.clone(),
        name: input.name.clone(),
        created_by_ext: ext_id.to_owned(),
    });
    json_store::write(&path, &list)?;
    Ok(json!({ "created": true, "id": id, "name": input.name }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSessionsBatchRequest {
    #[serde(default)]
    label: Option<String>,
    items: Vec<GameSessionsInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GameSessionsInput {
    key: String,
    #[serde(default)]
    sessions: Vec<BatchSessionRow>,
    #[serde(default)]
    playtime_mins: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchSessionRow {
    #[serde(default)]
    id: Option<String>,
    started: String,
    seconds: u64,
}

type PreparedSessions = Vec<(String, Vec<(i64, i64, Session)>, Option<u64>)>;

fn prepare_sessions_batch(
    items: Vec<GameSessionsInput>,
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    hash: fn(&[u8]) -> String,
    running: &dyn Fn(&irori_core::GameId) -> bool,
) -> Result<PreparedSessions> {
    let now = unix_now() as i64;
    let max_stamp = now.saturating_add(FUTURE_LEEWAY_SECS);
    let user_snap = userdata.snapshot();
    let mut total_rows = 0usize;
    let mut prepared = Vec::with_capacity(items.len());

    for item in items {
        let id = parse_game_id(&item.key)?;
        ensure!(
            !running(&id),
            "cannot import sessions while game is running"
        );
        let _game = lib
            .entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == item.key
                    && visible_with_scopes(g, &user_snap, scopes, lib.hidden_locked)
            })
            .context("unavailable game")?;
        ensure!(
            item.sessions.len() <= MAX_SESSIONS_PER_GAME,
            "exceeds {MAX_SESSIONS_PER_GAME} sessions for one game"
        );
        total_rows = total_rows.saturating_add(item.sessions.len());
        ensure!(
            total_rows <= MAX_SESSIONS_PER_CALL,
            "exceeds {MAX_SESSIONS_PER_CALL} total sessions per call"
        );
        if let Some(mins) = item.playtime_mins {
            ensure!(mins <= MAX_PLAYTIME_MINS, "playtime_mins exceeds limit");
        }

        let mut spans: Vec<(i64, i64, Session)> = Vec::with_capacity(item.sessions.len());
        for row in item.sessions {
            let start = parse_rfc3339(&row.started).context("invalid session timestamp")?;
            ensure!(
                (1..=MAX_SESSION_SECS).contains(&row.seconds),
                "session duration must be 1s..=7d"
            );
            let end = start.saturating_add(row.seconds as i64);
            ensure!(
                start >= 0 && start <= max_stamp && end <= max_stamp,
                "session timestamp out of range"
            );
            let row_id = row
                .id
                .unwrap_or_else(|| format!("{}:{}", row.started, row.seconds));
            let stable = hash(format!("{ext_id}\0{}\0{row_id}", item.key).as_bytes());
            spans.push((
                start,
                end,
                Session {
                    game: item.key.clone(),
                    manual_id: Some(format!("ext-{stable}")),
                    started: row.started,
                    seconds: row.seconds,
                    manual: true,
                    ..Default::default()
                },
            ));
        }
        spans.sort_by_key(|(s, _, _)| *s);
        for pair in spans.windows(2) {
            ensure!(
                pair[0].1 <= pair[1].0,
                "overlapping sessions within the same call for '{}'",
                item.key
            );
        }
        prepared.push((item.key, spans, item.playtime_mins));
    }
    Ok(prepared)
}

fn apply_playtime_updates(
    userdata: &UserDataService,
    per_game_updates: &[(String, Vec<Session>, Option<u64>)],
) -> (BTreeMap<String, Option<PlaytimeRecord>>, Vec<String>) {
    let mut playtime_before: BTreeMap<String, Option<PlaytimeRecord>> = BTreeMap::new();
    let mut touched_keys = Vec::new();
    if per_game_updates.is_empty() {
        return (playtime_before, touched_keys);
    }
    userdata.update(None, |data| {
        for (key, sessions, mins_floor) in per_game_updates {
            playtime_before
                .entry(key.clone())
                .or_insert_with(|| data.playtime.get(key).cloned());
            let rec = data.playtime.entry(key.clone()).or_default();
            let mut total_secs = crate::userdata::record_seconds(rec);
            for s in sessions {
                total_secs = total_secs.saturating_add(s.seconds);
                let stamp = parse_rfc3339(&s.started);
                if rec
                    .first_played
                    .as_deref()
                    .and_then(parse_rfc3339)
                    .is_none_or(|old| Some(old) > stamp)
                {
                    rec.first_played = Some(s.started.clone());
                }
                if rec
                    .last_played
                    .as_deref()
                    .and_then(parse_rfc3339)
                    .is_none_or(|old| Some(old) < stamp)
                {
                    rec.last_played = Some(s.started.clone());
                }
                if data
                    .first_seen
                    .get(key)
                    .and_then(|s| parse_rfc3339(s))
                    .is_none_or(|old| Some(old) > stamp)
                {
                    data.first_seen.insert(key.clone(), s.started.clone());
                }
            }
            if let Some(mins) = mins_floor {
                total_secs = total_secs.max(mins.saturating_mul(60));
            }
            rec.total_minutes = total_secs / 60;
            rec.extra_seconds = total_secs % 60;
            touched_keys.push(key.clone());
        }
    });
    (playtime_before, touched_keys)
}

pub(crate) fn add_sessions_batch(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    params: Value,
    hash: fn(&[u8]) -> String,
    running: &dyn Fn(&irori_core::GameId) -> bool,
) -> Result<Value> {
    let req: AddSessionsBatchRequest = serde_json::from_value(params)?;
    ensure!(
        (1..=MAX_BATCH_SESSION_GAMES).contains(&req.items.len()),
        "add_sessions requires 1..={MAX_BATCH_SESSION_GAMES} games"
    );
    let prepared = prepare_sessions_batch(req.items, userdata, lib, ext_id, scopes, hash, running)?;

    let mut existing = crate::sessions::read_all();
    let existing_ids: BTreeSet<String> = existing
        .iter()
        .filter_map(|s| s.manual_id.clone())
        .collect();
    let mut existing_spans: BTreeMap<String, Vec<(i64, i64)>> = BTreeMap::new();
    for s in &existing {
        if let Some(st) = parse_rfc3339(&s.started) {
            existing_spans
                .entry(s.game.clone())
                .or_default()
                .push((st, st.saturating_add(s.seconds as i64)));
        }
    }

    let mut added_sessions: Vec<Session> = Vec::new();
    let mut added_ids: Vec<String> = Vec::new();
    let mut skipped_overlap = 0usize;
    let mut per_game_updates: Vec<(String, Vec<Session>, Option<u64>)> = Vec::new();

    for (key, spans, mins) in prepared {
        let existing_for_game = existing_spans.get(&key);
        let mut game_added = Vec::new();
        for (start, end, sess) in spans {
            if sess
                .manual_id
                .as_deref()
                .is_some_and(|mid| existing_ids.contains(mid))
            {
                skipped_overlap += 1;
                continue;
            }
            let overlaps = existing_for_game.is_some_and(|list| {
                list.iter().any(|&(es, ee)| {
                    start < ee.saturating_add(OVERLAP_TOLERANCE_SECS)
                        && end > es.saturating_sub(OVERLAP_TOLERANCE_SECS)
                })
            });
            if overlaps {
                skipped_overlap += 1;
                continue;
            }
            if let Some(mid) = &sess.manual_id {
                added_ids.push(mid.clone());
            }
            added_sessions.push(sess.clone());
            game_added.push(sess);
        }
        if !game_added.is_empty() || mins.is_some() {
            per_game_updates.push((key, game_added, mins));
        }
    }

    if !added_sessions.is_empty() {
        existing.extend(added_sessions.iter().cloned());
        existing.sort_by_key(|s| parse_rfc3339(&s.started).unwrap_or(0));
        crate::sessions::replace_all(&existing)?;
    }

    let (playtime_before, touched_keys) = apply_playtime_updates(userdata, &per_game_updates);

    let undo_id = if !added_ids.is_empty() || !playtime_before.is_empty() {
        let label = req
            .label
            .unwrap_or_else(|| format!("Import {} sessions", added_sessions.len()));
        Some(ExtensionUndoLedger::push(
            ext_id,
            label,
            UndoKind::SessionsImport {
                manual_ids: added_ids,
                playtime_before,
            },
        )?)
    } else {
        None
    };

    Ok(json!({
        "added": added_sessions.len(),
        "skipped_overlap": skipped_overlap,
        "touched_keys": touched_keys,
        "undo_id": undo_id,
    }))
}
