//! Library structure CRUD (`categories`, `smart_categories`, `statuses`) and
//! batch session import (`sessions.add_batch`) with overlap deduplication and undo.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, ensure};
use irori_core::{
    Paths,
    game::PlaytimeRecord,
    util::{parse_rfc3339, unix_now},
};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::play_status::PlayStatus;
use crate::smart_categories::{CategoryLook, Condition, Match, SmartCategory};
use crate::{LibrarySnapshot, Session, UserDataService};

use super::batch_undo::{ExtensionUndoLedger, UndoKind, valid_cat_name};
use super::query::resolve_visible_game;
use super::{ExtensionScopes, req_str, safe_text, strict_obj};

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

fn parse_look(m: &serde_json::Map<String, Value>) -> CategoryLook {
    CategoryLook {
        pinned: m.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        colour: m.get("colour").and_then(Value::as_str).map(str::to_owned),
        icon: m.get("icon").and_then(Value::as_str).map(str::to_owned),
        ..Default::default()
    }
}

pub(crate) fn create_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let m = strict_obj(&params, &["name", "colour", "icon", "pinned"])?;
    let name = req_str(m, "name")?.to_owned();
    ensure!(valid_cat_name(&name), "invalid category name");
    let (low, look, mut created) = (name.to_lowercase(), parse_look(m), false);
    ud.update_if(None, |d| {
        if d.categories.len() >= 256
            || d.categories.keys().any(|k| k.to_lowercase() == low)
            || d.smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == low)
        {
            return false;
        }
        d.categories.insert(name.clone(), BTreeSet::new());
        if !look.is_empty() {
            d.category_looks.insert(name.clone(), look.clone());
        }
        created = true;
        true
    });
    let undo_id = created
        .then(|| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Create category '{name}'"),
                UndoKind::CategoryCreate { name: name.clone() },
            )
        })
        .transpose()?;
    Ok(json!({ "created": created, "name": name, "undo_id": undo_id }))
}

pub(crate) fn rename_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let m = strict_obj(&params, &["from", "to"])?;
    let (from, to) = (req_str(m, "from")?.to_owned(), req_str(m, "to")?.to_owned());
    ensure!(
        valid_cat_name(&from) && valid_cat_name(&to),
        "invalid category name"
    );
    let (to_low, mut renamed) = (to.to_lowercase(), false);
    ud.update_if(None, |d| {
        if !d.categories.contains_key(&from)
            || d.categories
                .keys()
                .any(|k| k != &from && k.to_lowercase() == to_low)
        {
            return false;
        }
        if let Some(members) = d.categories.remove(&from) {
            d.categories.insert(to.clone(), members);
            if let Some(l) = d.category_looks.remove(&from) {
                d.category_looks.insert(to.clone(), l);
            }
            renamed = true;
        }
        renamed
    });
    let undo_id = renamed
        .then(|| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Rename '{from}' -> '{to}'"),
                UndoKind::CategoryRename { from, to },
            )
        })
        .transpose()?;
    Ok(json!({ "renamed": renamed, "undo_id": undo_id }))
}

pub(crate) fn delete_category(ud: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let name = req_str(strict_obj(&params, &["name"])?, "name")?.to_owned();
    ensure!(valid_cat_name(&name), "invalid category name");
    let mut removed = None;
    ud.update_if(None, |d| match d.categories.remove(&name) {
        Some(members) => {
            removed = Some((members, d.category_looks.remove(&name)));
            true
        }
        None => false,
    });
    let undo_id = removed
        .map(|(members, look)| {
            ExtensionUndoLedger::push(
                ext_id,
                format!("Delete category '{name}'"),
                UndoKind::CategoryDelete {
                    name,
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

pub(crate) fn create_smart_category(
    ud: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let m = strict_obj(
        &params,
        &[
            "name",
            "match",
            "rules",
            "leave_out",
            "colour",
            "icon",
            "pinned",
        ],
    )?;
    let name = req_str(m, "name")?.to_owned();
    ensure!(valid_cat_name(&name), "invalid smart category name");
    let matching: Match = m
        .get("match")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    let rules_raw = m
        .get("rules")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let leave_raw = m
        .get("leave_out")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    ensure!(
        rules_raw.len().saturating_add(leave_raw.len()) <= MAX_SMART_CONDITIONS,
        "too many conditions"
    );
    for raw in rules_raw.iter().chain(&leave_raw) {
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
            "unknown rule field"
        );
        Ok(cs.into_iter().filter_map(|c| c.rule).collect())
    };
    let id = format!(
        "ext-{}-{}",
        irori_core::paths::sanitize(ext_id),
        uuid::Uuid::new_v4().simple()
    );
    let mut cat = SmartCategory::new(&name, matching, parse(rules_raw)?, parse(leave_raw)?);
    cat.look = parse_look(m);
    cat.extra
        .insert("created_by_ext".into(), Value::String(ext_id.to_owned()));
    let (low, mut ok) = (name.to_lowercase(), false);
    ud.update_if(None, |d| {
        if d.smart_categories.len() >= 128
            || d.smart_categories
                .values()
                .any(|c| c.name.to_lowercase() == low)
        {
            return false;
        }
        d.smart_categories.insert(id.clone(), cat.clone());
        ok = true;
        true
    });
    ensure!(ok, "smart category exists or limit reached");
    let undo_id = ExtensionUndoLedger::push(
        ext_id,
        format!("Create smart category '{name}'"),
        UndoKind::SmartCategoryCreate { id: id.clone() },
    )?;
    Ok(json!({ "id": id, "name": name, "undo_id": undo_id }))
}

fn validate_rule_json(v: &Value, depth: usize) -> Result<()> {
    ensure!(depth <= MAX_SMART_RULE_DEPTH, "smart rule depth exceeded");
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if (k == "in" || k == "values")
                    && let Some(a) = val.as_array()
                {
                    ensure!(a.len() <= MAX_SMART_IN_VALUES, "smart rule list too large");
                }
                validate_rule_json(val, depth + 1)?;
            }
        }
        Value::Array(a) => {
            ensure!(a.len() <= MAX_SMART_IN_VALUES, "smart rule array too large");
            for item in a {
                validate_rule_json(item, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn delete_smart_category(
    ud: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<Value> {
    let id = req_str(strict_obj(&params, &["id"])?, "id")?.to_owned();
    let mut removed = None;
    ud.update_if(None, |d| {
        if d.smart_categories
            .get(&id)
            .and_then(|c| c.extra.get("created_by_ext"))
            .and_then(Value::as_str)
            != Some(ext_id)
        {
            return false;
        }
        removed = d.smart_categories.remove(&id);
        removed.is_some()
    });
    let cat = removed.context("smart category missing or not owned")?;
    let undo_id = ExtensionUndoLedger::push(
        ext_id,
        format!("Delete smart category '{}'", cat.name),
        UndoKind::SmartCategoryDelete {
            id,
            category: Box::new(cat),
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
    items.extend(custom.into_iter().map(|c| json!({ "id": c.id, "name": c.name, "builtin": false, "created_by_ext": c.created_by_ext })));
    Ok(json!({ "items": items }))
}

pub(crate) fn create_status(ext_id: &str, params: Value) -> Result<Value> {
    let name = req_str(strict_obj(&params, &["name"])?, "name")?.to_owned();
    ensure!(valid_cat_name(&name), "invalid status name");
    let path = Paths::get().state_dir().join("ext-statuses.json");
    let mut list: Vec<CustomStatus> = json_store::read(&path)?.unwrap_or_default();
    ensure!(list.len() < 32, "custom status limit reached");
    let low = name.to_lowercase();
    if let Some(ex) = list.iter().find(|s| s.name.to_lowercase() == low) {
        return Ok(json!({ "created": false, "id": ex.id, "name": ex.name }));
    }
    let slug: String = low
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let id = format!("custom:{slug}");
    list.push(CustomStatus {
        id: id.clone(),
        name: name.clone(),
        created_by_ext: ext_id.to_owned(),
    });
    json_store::write(&path, &list)?;
    Ok(json!({ "created": true, "id": id, "name": name }))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct GameSessionsIn {
    key: String,
    sessions: Vec<SessionRowIn>,
    playtime_mins: Option<u64>,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct SessionRowIn {
    id: Option<String>,
    started: String,
    seconds: u64,
}

pub(crate) fn add_sessions_batch(
    ud: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: ExtensionScopes,
    params: Value,
    hash: fn(&[u8]) -> String,
    running: &dyn Fn(&irori_core::GameId) -> bool,
) -> Result<Value> {
    let m = strict_obj(&params, &["label", "items"])?;
    let label_opt = m.get("label").and_then(Value::as_str).map(str::to_owned);
    let items: Vec<GameSessionsIn> =
        serde_json::from_value(m.get("items").cloned().context("missing 'items'")?)?;
    ensure!(
        (1..=MAX_BATCH_SESSION_GAMES).contains(&items.len()),
        "add_sessions requires 1..=200 games"
    );

    let (max_ts, snap) = (
        (unix_now() as i64).saturating_add(FUTURE_LEEWAY_SECS),
        ud.snapshot(),
    );
    let (mut total, mut prepared) = (0usize, Vec::with_capacity(items.len()));
    for item in items {
        let (id, _) = resolve_visible_game(lib, &snap, &item.key, scopes)?;
        ensure!(!running(&id), "game is running");
        total = total.saturating_add(item.sessions.len());
        ensure!(
            item.sessions.len() <= MAX_SESSIONS_PER_GAME && total <= MAX_SESSIONS_PER_CALL,
            "session cap exceeded"
        );
        ensure!(
            item.playtime_mins.is_none_or(|v| v <= MAX_PLAYTIME_MINS),
            "playtime_mins exceeded"
        );
        let mut spans = Vec::with_capacity(item.sessions.len());
        for row in item.sessions {
            let st = parse_rfc3339(&row.started).context("invalid timestamp")?;
            let end = st.saturating_add(row.seconds as i64);
            ensure!(
                (1..=MAX_SESSION_SECS).contains(&row.seconds)
                    && st >= 0
                    && st <= max_ts
                    && end <= max_ts,
                "invalid session"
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
        ensure!(
            spans.windows(2).all(|w| w[0].1 <= w[1].0),
            "overlapping sessions in call"
        );
        prepared.push((item.key, spans, item.playtime_mins));
    }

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
                .is_some_and(|i| ex_ids.contains(i))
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
            if let Some(i) = &sess.manual_id {
                added_ids.push(i.clone());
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
    let (mut playtime_before, mut touched_keys) = (
        BTreeMap::<String, Option<PlaytimeRecord>>::new(),
        Vec::new(),
    );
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
                if let Some(v) = floor {
                    secs = secs.max(v.saturating_mul(60));
                }
                (rec.total_minutes, rec.extra_seconds) = (secs / 60, secs % 60);
                touched_keys.push(key.clone());
            }
        });
    }
    let undo_id = (!added_ids.is_empty() || !playtime_before.is_empty())
        .then(|| {
            let lbl = label_opt.unwrap_or_else(|| format!("Import {} sessions", added.len()));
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
