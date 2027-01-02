//! Library structure CRUD (`categories`, `smart_categories`, `statuses`) and
//! batch session import (`sessions.add_batch`) with overlap deduplication and undo.

use std::collections::{BTreeMap, BTreeSet};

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
const MAX_SESSION_SECS: u64 = 7 * 86_400;
const MAX_PLAYTIME_MINS: u64 = 10_000_000;
const FUTURE_LEEWAY_SECS: i64 = 86_400;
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

pub(crate) fn create_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let i: CategoryCreateInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&i.name), "invalid category name");
    let lower = i.name.to_lowercase();
    let mut created = false;
    ud.update_if(None, |d| {
        if d.categories.len() >= 256
            || d.categories.keys().any(|k| k.to_lowercase() == lower)
            || d.smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == lower)
        {
            return false;
        }
        d.categories.insert(i.name.clone(), BTreeSet::new());
        let look = CategoryLook {
            pinned: i.pinned,
            colour: i.colour.clone(),
            icon: i.icon.clone(),
            ..Default::default()
        };
        if !look.is_empty() {
            d.category_looks.insert(i.name.clone(), look);
        }
        created = true;
        true
    });
    let undo_id = created
        .then(|| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Create category '{}'", i.name),
                UndoKind::CategoryCreate {
                    name: i.name.clone(),
                },
            )
        })
        .transpose()?;
    Ok(json!({ "created": created, "name": i.name, "undo_id": undo_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryRenameInput {
    from: String,
    to: String,
}

pub(crate) fn rename_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let i: CategoryRenameInput = serde_json::from_value(params)?;
    ensure!(
        valid_cat_name(&i.from) && valid_cat_name(&i.to),
        "invalid category name"
    );
    let to_lower = i.to.to_lowercase();
    let mut renamed = false;
    ud.update_if(None, |d| {
        if !d.categories.contains_key(&i.from)
            || d.categories
                .keys()
                .any(|k| k != &i.from && k.to_lowercase() == to_lower)
        {
            return false;
        }
        if let Some(m) = d.categories.remove(&i.from) {
            d.categories.insert(i.to.clone(), m);
            if let Some(l) = d.category_looks.remove(&i.from) {
                d.category_looks.insert(i.to.clone(), l);
            }
            renamed = true;
        }
        renamed
    });
    let undo_id = renamed
        .then(|| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Rename '{}' -> '{}'", i.from, i.to),
                UndoKind::CategoryRename {
                    from: i.from,
                    to: i.to,
                },
            )
        })
        .transpose()?;
    Ok(json!({ "renamed": renamed, "undo_id": undo_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameOnly {
    name: String,
}

pub(crate) fn delete_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let i: NameOnly = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&i.name), "invalid category name");
    let mut removed = None;
    ud.update_if(None, |d| {
        if let Some(m) = d.categories.remove(&i.name) {
            removed = Some((m, d.category_looks.remove(&i.name)));
            true
        } else {
            false
        }
    });
    let undo_id = removed
        .map(|(members, look)| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Delete category '{}'", i.name),
                UndoKind::CategoryDelete {
                    name: i.name,
                    members,
                    look,
                },
            )
        })
        .transpose()?;
    Ok(json!({ "deleted": undo_id.is_some(), "undo_id": undo_id }))
}

pub(crate) fn list_smart_categories(ud: &UserDataService) -> Value {
    let items: Vec<Value> = ud
        .snapshot()
        .smart_categories
        .iter()
        .map(|(id, c)| {
            json!({
                "id": id, "name": safe_text(&c.name, 64), "match": c.matching, "rules": c.rules,
                "leave_out": c.leave_out, "pinned": c.look.pinned, "colour": c.look.colour,
                "icon": c.look.icon, "created_by_ext": c.extra.get("created_by_ext"),
            })
        })
        .collect();
    json!({ "total": items.len(), "items": items })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmartCategoryInput {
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
    ud: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let i: SmartCategoryInput = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&i.name), "invalid smart category name");
    ensure!(
        i.rules.len().saturating_add(i.leave_out.len()) <= MAX_SMART_CONDITIONS,
        "exceeds {MAX_SMART_CONDITIONS} conditions"
    );
    for raw in i.rules.iter().chain(&i.leave_out) {
        validate_rule_json(raw, 1)?;
    }
    let parse = |vs: Vec<Value>| -> Result<Vec<crate::smart_categories::Rule>> {
        let cs: Vec<Condition> = vs
            .into_iter()
            .map(serde_json::from_value)
            .collect::<std::result::Result<_, _>>()
            .context("invalid rule")?;
        ensure!(
            cs.iter().all(|c| c.rule.is_some() && c.extra.is_empty()),
            "unknown rule field or kind"
        );
        Ok(cs.into_iter().filter_map(|c| c.rule).collect())
    };
    let (rules, leave_out) = (parse(i.rules)?, parse(i.leave_out)?);
    let id = format!(
        "ext-{}-{}",
        irori_core::paths::sanitize(ext_id),
        uuid::Uuid::new_v4().simple()
    );
    let mut cat = SmartCategory::new(&i.name, i.matching, rules, leave_out);
    cat.look = CategoryLook {
        pinned: i.pinned,
        colour: i.colour,
        icon: i.icon,
        ..Default::default()
    };
    cat.extra
        .insert("created_by_ext".into(), Value::String(ext_id.to_owned()));
    let lower = i.name.to_lowercase();
    let mut inserted = false;
    ud.update_if(None, |d| {
        if d.smart_categories.len() >= 128
            || d.smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == lower)
        {
            return false;
        }
        d.smart_categories.insert(id.clone(), cat.clone());
        inserted = true;
        true
    });
    ensure!(inserted, "smart category already exists or limit reached");
    let undo_id = ExtensionUndoLedger::push(
        ext_id,
        format!("Create smart category '{}'", i.name),
        UndoKind::SmartCategoryCreate { id: id.clone() },
    )?;
    Ok(json!({ "id": id, "name": i.name, "undo_id": undo_id }))
}

fn validate_rule_json(v: &Value, depth: usize) -> Result<()> {
    ensure!(
        depth <= MAX_SMART_RULE_DEPTH,
        "smart rule depth exceeds {MAX_SMART_RULE_DEPTH}"
    );
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if (k == "in" || k == "values")
                    && let Some(a) = val.as_array()
                {
                    ensure!(
                        a.len() <= MAX_SMART_IN_VALUES,
                        "smart rule list exceeds {MAX_SMART_IN_VALUES}"
                    );
                }
                validate_rule_json(val, depth + 1)?;
            }
        }
        Value::Array(a) => {
            ensure!(
                a.len() <= MAX_SMART_IN_VALUES,
                "smart rule array exceeds {MAX_SMART_IN_VALUES}"
            );
            for item in a {
                validate_rule_json(item, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdOnly {
    id: String,
}

pub(crate) fn delete_smart_category(
    ud: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let i: IdOnly = serde_json::from_value(params)?;
    let mut removed = None;
    ud.update_if(None, |d| {
        if d.smart_categories
            .get(&i.id)
            .and_then(|c| c.extra.get("created_by_ext"))
            .and_then(Value::as_str)
            != Some(ext_id)
        {
            return false;
        }
        removed = d.smart_categories.remove(&i.id);
        removed.is_some()
    });
    let cat = removed.context("smart category does not exist or is not owned by this extension")?;
    let undo_id = ExtensionUndoLedger::push(
        ext_id,
        format!("Delete smart category '{}'", cat.name),
        UndoKind::SmartCategoryDelete {
            id: i.id,
            category: cat,
        },
    )?;
    Ok(json!({ "deleted": true, "undo_id": undo_id }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomStatus {
    id: String,
    name: String,
    created_by_ext: String,
}

pub(crate) fn list_statuses() -> Result<Value> {
    let mut items: Vec<Value> = PlayStatus::ALL
        .iter()
        .map(|s| json!({ "id": s, "builtin": true }))
        .collect();
    let custom: Vec<CustomStatus> =
        json_store::read(&Paths::get().state_dir().join("ext-statuses.json"))?.unwrap_or_default();
    for c in custom {
        items.push(json!({ "id": c.id, "name": c.name, "builtin": false, "created_by_ext": c.created_by_ext }));
    }
    Ok(json!({ "items": items }))
}

pub(crate) fn create_status(ext_id: &str, params: Value) -> Result<Value> {
    let i: NameOnly = serde_json::from_value(params)?;
    ensure!(valid_cat_name(&i.name), "invalid status name");
    let path = Paths::get().state_dir().join("ext-statuses.json");
    let mut list: Vec<CustomStatus> = json_store::read(&path)?.unwrap_or_default();
    ensure!(list.len() < 32, "custom status limit (32) reached");
    let lower = i.name.to_lowercase();
    if let Some(ex) = list.iter().find(|s| s.name.to_lowercase() == lower) {
        return Ok(json!({ "created": false, "id": ex.id, "name": ex.name }));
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
        name: i.name.clone(),
        created_by_ext: ext_id.to_owned(),
    });
    json_store::write(&path, &list)?;
    Ok(json!({ "created": true, "id": id, "name": i.name }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSessionsReq {
    #[serde(default)]
    label: Option<String>,
    items: Vec<GameSessionsIn>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GameSessionsIn {
    key: String,
    #[serde(default)]
    sessions: Vec<SessionRowIn>,
    #[serde(default)]
    playtime_mins: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionRowIn {
    #[serde(default)]
    id: Option<String>,
    started: String,
    seconds: u64,
}

type Prepared = Vec<(String, Vec<(i64, i64, Session)>, Option<u64>)>;

fn prepare_sessions(
    items: Vec<GameSessionsIn>,
    ud: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    hash: fn(&[u8]) -> String,
    running: &dyn Fn(&irori_core::GameId) -> bool,
) -> Result<Prepared> {
    let max_stamp = (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS);
    let snap = ud.snapshot();
    let (mut total, mut out) = (0usize, Vec::with_capacity(items.len()));
    for item in items {
        let id = parse_game_id(&item.key)?;
        ensure!(
            !running(&id),
            "cannot import sessions while game is running"
        );
        lib.entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == item.key
                    && visible_with_scopes(g, &snap, scopes, lib.hidden_locked)
            })
            .context("unavailable game")?;
        ensure!(
            item.sessions.len() <= MAX_SESSIONS_PER_GAME,
            "exceeds {MAX_SESSIONS_PER_GAME} sessions/game"
        );
        total = total.saturating_add(item.sessions.len());
        ensure!(
            total <= MAX_SESSIONS_PER_CALL,
            "exceeds {MAX_SESSIONS_PER_CALL} total sessions"
        );
        ensure!(
            item.playtime_mins.is_none_or(|m| m <= MAX_PLAYTIME_MINS),
            "playtime_mins exceeds limit"
        );
        let mut spans = Vec::with_capacity(item.sessions.len());
        for row in item.sessions {
            let st = parse_rfc3339(&row.started).context("invalid session timestamp")?;
            ensure!(
                (1..=MAX_SESSION_SECS).contains(&row.seconds),
                "session duration must be 1s..=7d"
            );
            let end = st.saturating_add(row.seconds as i64);
            ensure!(
                st >= 0 && st <= max_stamp && end <= max_stamp,
                "session timestamp out of range"
            );
            let rid = row
                .id
                .unwrap_or_else(|| format!("{}:{}", row.started, row.seconds));
            let stable = hash(format!("{ext_id}\0{}\0{rid}", item.key).as_bytes());
            spans.push((
                st,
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
        for w in spans.windows(2) {
            ensure!(
                w[0].1 <= w[1].0,
                "overlapping sessions within the same call for '{}'",
                item.key
            );
        }
        out.push((item.key, spans, item.playtime_mins));
    }
    Ok(out)
}

pub(crate) fn add_sessions_batch(
    ud: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    params: Value,
    hash: fn(&[u8]) -> String,
    running: &dyn Fn(&irori_core::GameId) -> bool,
) -> Result<Value> {
    let req: AddSessionsReq = serde_json::from_value(params)?;
    ensure!(
        (1..=MAX_BATCH_SESSION_GAMES).contains(&req.items.len()),
        "add_sessions requires 1..={MAX_BATCH_SESSION_GAMES} games"
    );
    let prepared = prepare_sessions(req.items, ud, lib, ext_id, scopes, hash, running)?;

    let mut existing = crate::sessions::read_all();
    let ex_ids: BTreeSet<String> = existing
        .iter()
        .filter_map(|s| s.manual_id.clone())
        .collect();
    let mut ex_spans: BTreeMap<String, Vec<(i64, i64)>> = BTreeMap::new();
    for s in &existing {
        if let Some(st) = parse_rfc3339(&s.started) {
            ex_spans
                .entry(s.game.clone())
                .or_default()
                .push((st, st.saturating_add(s.seconds as i64)));
        }
    }
    let (mut added, mut added_ids, mut skipped, mut updates) =
        (Vec::new(), Vec::new(), 0usize, Vec::new());
    for (key, spans, mins) in prepared {
        let ex = ex_spans.get(&key);
        let mut game_added = Vec::new();
        for (st, end, sess) in spans {
            let dup = sess
                .manual_id
                .as_deref()
                .is_some_and(|m| ex_ids.contains(m))
                || ex.is_some_and(|l| {
                    l.iter().any(|&(es, ee)| {
                        st < ee.saturating_add(OVERLAP_TOLERANCE_SECS)
                            && end > es.saturating_sub(OVERLAP_TOLERANCE_SECS)
                    })
                });
            if dup {
                skipped += 1;
                continue;
            }
            if let Some(m) = &sess.manual_id {
                added_ids.push(m.clone());
            }
            added.push(sess.clone());
            game_added.push(sess);
        }
        if !game_added.is_empty() || mins.is_some() {
            updates.push((key, game_added, mins));
        }
    }
    if !added.is_empty() {
        existing.extend(added.iter().cloned());
        existing.sort_by_key(|s| parse_rfc3339(&s.started).unwrap_or(0));
        crate::sessions::replace_all(&existing)?;
    }
    let (mut playtime_before, mut touched_keys): (
        BTreeMap<String, Option<PlaytimeRecord>>,
        Vec<String>,
    ) = (BTreeMap::new(), Vec::new());
    if !updates.is_empty() {
        ud.update(None, |d| {
            for (key, sessions, floor) in &updates {
                playtime_before
                    .entry(key.clone())
                    .or_insert_with(|| d.playtime.get(key).cloned());
                let rec = d.playtime.entry(key.clone()).or_default();
                let mut secs = crate::userdata::record_seconds(rec);
                for s in sessions {
                    secs = secs.saturating_add(s.seconds);
                    let ts = parse_rfc3339(&s.started);
                    if rec
                        .first_played
                        .as_deref()
                        .and_then(parse_rfc3339)
                        .is_none_or(|o| Some(o) > ts)
                    {
                        rec.first_played = Some(s.started.clone());
                    }
                    if rec
                        .last_played
                        .as_deref()
                        .and_then(parse_rfc3339)
                        .is_none_or(|o| Some(o) < ts)
                    {
                        rec.last_played = Some(s.started.clone());
                    }
                    if d.first_seen
                        .get(key)
                        .and_then(|v| parse_rfc3339(v))
                        .is_none_or(|o| Some(o) > ts)
                    {
                        d.first_seen.insert(key.clone(), s.started.clone());
                    }
                }
                if let Some(m) = floor {
                    secs = secs.max(m.saturating_mul(60));
                }
                rec.total_minutes = secs / 60;
                rec.extra_seconds = secs % 60;
                touched_keys.push(key.clone());
            }
        });
    }
    let undo_id = (!added_ids.is_empty() || !playtime_before.is_empty())
        .then(|| {
            let lbl = req
                .label
                .unwrap_or_else(|| format!("Import {} sessions", added.len()));
            ExtensionUndoLedger::push(
                ext_id,
                lbl,
                UndoKind::SessionsImport {
                    manual_ids: added_ids,
                    playtime_before,
                },
            )
        })
        .transpose()?;
    Ok(
        json!({ "added": added.len(), "skipped_overlap": skipped, "touched_keys": touched_keys, "undo_id": undo_id }),
    )
}
