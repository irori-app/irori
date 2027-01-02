//! Transactional batch library edits (`host.library.apply_batch`) and
//! persistent 10-entry per-extension undo ledger.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use irori_core::game::{GameLink, GameOverrides, PlaytimeRecord};
use irori_core::{GameId, Paths, Runner, paths::sanitize, util};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::journal::{JournalEntry, LeftOff};
use crate::play_status::{PlayStatus, PlayStatusRecord, StatusChange, record as record_status};
use crate::smart_categories::{CategoryLook, SmartCategory};
use crate::{LibrarySnapshot, UserData, UserDataService};

use super::live_achievements::ExtAchievementDef;
use super::query::resolve_visible_game;
use super::{
    ExtensionScopes, W_CATS, W_FAV, W_HIDDEN, W_META, W_NOTES, W_RATING, W_STATUS, safe_text,
};

pub const MAX_UNDO_ENTRIES: usize = 10;
pub const MAX_BATCH_ITEMS: usize = 500;
const META_KEYS: &str = "title sort_title description developer publisher genres release_date series themes critic_score age_ratings links";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GameUndoSnapshot {
    pub favourite: bool,
    pub hidden: bool,
    pub rating: Option<u8>,
    pub play_status: Option<PlayStatusRecord>,
    pub status_history: Vec<StatusChange>,
    pub categories: Vec<String>,
    pub overrides: Option<GameOverrides>,
    pub left_off: Option<LeftOff>,
    pub added_note_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum UndoKind {
    BatchEdit {
        before: BTreeMap<String, GameUndoSnapshot>,
        #[serde(default)]
        created_categories: Vec<String>,
    },
    CategoryCreate {
        name: String,
    },
    CategoryRename {
        from: String,
        to: String,
    },
    CategoryDelete {
        name: String,
        members: BTreeSet<String>,
        look: Option<CategoryLook>,
    },
    SmartCategoryCreate {
        id: String,
    },
    SmartCategoryDelete {
        id: String,
        category: Box<SmartCategory>,
    },
    SessionsImport {
        manual_ids: Vec<String>,
        playtime_before: BTreeMap<String, Option<PlaytimeRecord>>,
    },
    AchievementsSet {
        before: BTreeMap<String, Option<Vec<ExtAchievementDef>>>,
    },
    ArtSet {
        before: Vec<super::art_local::ArtUndoItem>,
    },
    LocalGameAdd {
        app_name: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct UndoEntry {
    pub id: String,
    pub label: String,
    pub created_at_unix: u64,
    pub kind: UndoKind,
}

pub(crate) struct ExtensionUndoLedger;

impl ExtensionUndoLedger {
    fn path(ext_id: &str) -> PathBuf {
        Paths::get()
            .config
            .join("extensions")
            .join(sanitize(ext_id))
            .join("undo.json")
    }
    pub fn push(ext_id: &str, label: impl Into<String>, kind: UndoKind) -> Result<String> {
        let path = Self::path(ext_id);
        let mut entries: Vec<UndoEntry> = json_store::read(&path)?.unwrap_or_default();
        let id = uuid::Uuid::new_v4().simple().to_string();
        entries.push(UndoEntry {
            id: id.clone(),
            label: safe_text(&label.into(), 120),
            created_at_unix: util::unix_now(),
            kind,
        });
        if entries.len() > MAX_UNDO_ENTRIES {
            entries.drain(0..entries.len() - MAX_UNDO_ENTRIES);
        }
        json_store::write(&path, &entries)?;
        Ok(id)
    }
    pub fn list(ext_id: &str) -> Result<Vec<Value>> {
        let entries: Vec<UndoEntry> = json_store::read(&Self::path(ext_id))?.unwrap_or_default();
        Ok(entries
            .into_iter()
            .rev()
            .map(|e| json!({ "id": e.id, "label": e.label, "created_at_unix": e.created_at_unix }))
            .collect())
    }
    pub fn pop(ext_id: &str, undo_id: Option<&str>) -> Result<Option<UndoEntry>> {
        let path = Self::path(ext_id);
        let mut entries: Vec<UndoEntry> = json_store::read(&path)?.unwrap_or_default();
        let entry = match undo_id {
            Some(t) => entries
                .iter()
                .position(|e| e.id == t)
                .map(|i| entries.remove(i)),
            None => entries.pop(),
        };
        if entry.is_some() {
            json_store::write(&path, &entries)?;
        }
        Ok(entry)
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct BatchItem {
    key: String,
    status: Option<Option<PlayStatus>>,
    add_categories: Vec<String>,
    remove_categories: Vec<String>,
    favourite: Option<bool>,
    rating: Option<u8>,
    hidden: Option<bool>,
    left_off: Option<Option<String>>,
    note: Option<String>,
    metadata: Option<Map<String, Value>>,
}

fn validate_batch(
    items: &[BatchItem],
    snap: &UserData,
    lib: &LibrarySnapshot,
    s: ExtensionScopes,
) -> Result<()> {
    for it in items {
        resolve_visible_game(lib, snap, &it.key, s)?;
        ensure!(
            it.status.is_none() || s.has_w(W_STATUS),
            "missing library.write.status"
        );
        if !it.add_categories.is_empty() || !it.remove_categories.is_empty() {
            ensure!(
                s.has_w(W_CATS)
                    && it
                        .add_categories
                        .iter()
                        .chain(&it.remove_categories)
                        .all(|c| valid_cat_name(c)),
                "invalid category or missing scope"
            );
        }
        ensure!(
            it.favourite.is_none() || s.has_w(W_FAV),
            "missing library.write.favourite"
        );
        ensure!(
            it.rating
                .is_none_or(|r| s.has_w(W_RATING) && r <= crate::userdata::MAX_RATING),
            "invalid rating or scope"
        );
        ensure!(
            it.hidden.is_none() || (s.has_w(W_HIDDEN) && !lib.hidden_locked),
            "hidden write denied or PIN-locked"
        );
        ensure!(
            (it.left_off.is_none() && it.note.is_none()) || s.has_w(W_NOTES),
            "missing library.write.notes"
        );
        if let Some(m) = &it.metadata {
            ensure!(
                s.has_w(W_META) && m.keys().all(|k| META_KEYS.split(' ').any(|ok| ok == k)),
                "invalid metadata or scope"
            );
            ensure!(
                m.get("critic_score")
                    .is_none_or(|cs| cs.is_null() || cs.as_u64().is_some_and(|v| v <= 100)),
                "invalid critic_score"
            );
        }
    }
    Ok(())
}

fn toggle_set(set: &mut BTreeSet<String>, key: &str, on: bool) -> bool {
    if on {
        set.insert(key.to_owned())
    } else {
        set.remove(key)
    }
}
fn set_opt<V>(map: &mut BTreeMap<String, V>, key: String, val: Option<V>) {
    if let Some(v) = val {
        map.insert(key, v);
    } else {
        map.remove(&key);
    }
}

pub(crate) fn apply_batch(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let m = super::strict_obj(&params, &["label", "items"])?;
    let label_opt = m.get("label").and_then(Value::as_str).map(str::to_owned);
    let items: Vec<BatchItem> =
        serde_json::from_value(m.get("items").cloned().context("missing 'items'")?)?;
    ensure!(
        (1..=MAX_BATCH_ITEMS).contains(&items.len()),
        "apply_batch requires 1..={MAX_BATCH_ITEMS} items"
    );
    validate_batch(&items, &userdata.snapshot(), lib, scopes)?;

    let (now, today) = (util::now_rfc3339(), chrono::Utc::now().date_naive());
    let (mut before, mut created_cats, mut touched, mut fields, mut statuses) = (
        BTreeMap::new(),
        Vec::new(),
        BTreeSet::new(),
        BTreeSet::new(),
        Vec::new(),
    );

    userdata.update_if(None, |d| {
        for it in &items {
            let k = &it.key;
            let snap = before
                .entry(k.clone())
                .or_insert_with(|| capture_snapshot(d, k));
            let mut hit = false;
            let mut mark = |f: &'static str, ok: bool| {
                if ok {
                    hit = true;
                    fields.insert(f);
                }
            };
            if let Some(fav) = it.favourite {
                mark("favourite", toggle_set(&mut d.favourites, k, fav));
            }
            if let Some(r) = it.rating {
                mark(
                    "rating",
                    if r == 0 {
                        d.ratings.remove(k).is_some()
                    } else {
                        d.ratings.insert(k.clone(), r) != Some(r)
                    },
                );
            }
            if let Some(hid) = it.hidden {
                mark("hidden", toggle_set(&mut d.hidden, k, hid));
            }
            if let Some(next) = it.status {
                let prev = d.play_status.get(k).map(|r| r.status);
                if prev != next {
                    set_opt(
                        &mut d.play_status,
                        k.clone(),
                        next.map(|s| PlayStatusRecord {
                            status: s,
                            since: now.clone(),
                        }),
                    );
                    record_status(
                        d.status_history.entry(k.clone()).or_default(),
                        StatusChange {
                            at: now.clone(),
                            status: next,
                        },
                    );
                    statuses.push(json!({ "key": k, "from": prev, "to": next }));
                    mark("status", true);
                }
            }
            for cat in &it.add_categories {
                if !d.categories.contains_key(cat) && d.categories.len() < 256 {
                    created_cats.push(cat.clone());
                }
                mark(
                    "categories",
                    d.categories
                        .entry(cat.clone())
                        .or_default()
                        .insert(k.clone()),
                );
            }
            for cat in &it.remove_categories {
                mark(
                    "categories",
                    d.categories.get_mut(cat).is_some_and(|s| s.remove(k)),
                );
            }
            if let Some(lo) = &it.left_off {
                let c = match lo.as_deref().and_then(|t| LeftOff::new(t, &now)) {
                    Some(v) => d.left_off.insert(k.clone(), v).is_none(),
                    None => d.left_off.remove(k).is_some(),
                };
                mark("notes", c);
            }
            if let Some(txt) = &it.note {
                let cleaned = safe_text(txt, 4_000);
                if !cleaned.is_empty() {
                    let nid = crate::journal::new_id();
                    d.journal
                        .entry(k.clone())
                        .or_default()
                        .entry(today)
                        .or_default()
                        .push(JournalEntry {
                            id: nid.clone(),
                            text: cleaned,
                            updated: now.clone(),
                            ..Default::default()
                        });
                    snap.added_note_ids.push(nid);
                    mark("notes", true);
                }
            }
            if let Some(meta) = &it.metadata {
                let mut ov = d.overrides.get(k).cloned().unwrap_or_default();
                let prev = ov.clone();
                apply_metadata_patch(&mut ov, meta);
                if ov != prev {
                    set_opt(&mut d.overrides, k.clone(), (!ov.is_empty()).then_some(ov));
                    mark("metadata", true);
                }
            }
            if hit {
                touched.insert(k.clone());
            }
        }
        !touched.is_empty()
    });

    let undo_id = (!touched.is_empty())
        .then(|| {
            before.retain(|k, _| touched.contains(k));
            let lbl = label_opt.unwrap_or_else(|| format!("Batch edit ({} games)", touched.len()));
            ExtensionUndoLedger::push(
                ext_id,
                lbl,
                UndoKind::BatchEdit {
                    before,
                    created_categories: created_cats,
                },
            )
        })
        .transpose()?;
    Ok(json!({
        "changed": touched.len(), "undo_id": undo_id,
        "touched_keys": touched.into_iter().collect::<Vec<_>>(),
        "changed_fields": fields.into_iter().collect::<Vec<_>>(),
        "status_changes": statuses,
    }))
}

pub(crate) fn undo(
    userdata: &UserDataService,
    ext_id: &str,
    params: Value,
) -> Result<super::Operation> {
    let Some(entry) =
        ExtensionUndoLedger::pop(ext_id, params.get("undo_id").and_then(Value::as_str))?
    else {
        return Ok(super::Operation::Reply(json!({ "undone": false })));
    };
    let (id, label) = (entry.id, entry.label);
    match entry.kind {
        UndoKind::BatchEdit {
            before,
            created_categories,
        } => userdata.update(None, |d| {
            for (k, snap) in before {
                restore_snapshot(d, &k, snap);
            }
            for c in created_categories {
                if d.categories.get(&c).is_some_and(BTreeSet::is_empty) {
                    d.categories.remove(&c);
                }
            }
        }),
        UndoKind::CategoryCreate { name } => userdata.update(None, |d| {
            d.categories.remove(&name);
            d.category_looks.remove(&name);
        }),
        UndoKind::CategoryRename { from, to } => userdata.update(None, |d| {
            if let Some(m) = d.categories.remove(&to) {
                d.categories.insert(from.clone(), m);
            }
            if let Some(l) = d.category_looks.remove(&to) {
                d.category_looks.insert(from, l);
            }
        }),
        UndoKind::CategoryDelete {
            name,
            members,
            look,
        } => userdata.update(None, |d| {
            d.categories.insert(name.clone(), members);
            if let Some(l) = look {
                d.category_looks.insert(name, l);
            }
        }),
        UndoKind::SmartCategoryCreate { id } => userdata.update(None, |d| {
            d.smart_categories.remove(&id);
        }),
        UndoKind::SmartCategoryDelete { id, category } => userdata.update(None, |d| {
            d.smart_categories.insert(id, *category);
        }),
        UndoKind::SessionsImport {
            manual_ids,
            playtime_before,
        } => {
            let drops: BTreeSet<String> = manual_ids.into_iter().collect();
            let mut all = crate::sessions::read_all();
            all.retain(|s| s.manual_id.as_deref().is_none_or(|i| !drops.contains(i)));
            crate::sessions::replace_all(&all)?;
            userdata.update(None, |d| {
                for (k, p) in playtime_before {
                    set_opt(&mut d.playtime, k, p);
                }
            });
        }
        UndoKind::AchievementsSet { before } => {
            super::live_achievements::restore_ext_sets(ext_id, before)?
        }
        UndoKind::ArtSet { before } => super::art_local::restore_art(userdata, before)?,
        UndoKind::LocalGameAdd { app_name } => {
            return Ok(super::Operation::RemoveLocal {
                app_name,
                undo_id: id,
                label,
            });
        }
    }
    Ok(super::Operation::Reply(
        json!({ "undone": true, "id": id, "label": label }),
    ))
}

fn capture_snapshot(d: &UserData, k: &str) -> GameUndoSnapshot {
    GameUndoSnapshot {
        favourite: d.favourites.contains(k),
        hidden: d.hidden.contains(k),
        rating: d.ratings.get(k).copied(),
        play_status: d.play_status.get(k).cloned(),
        status_history: d.status_history.get(k).cloned().unwrap_or_default(),
        categories: d
            .categories
            .iter()
            .filter(|(_, m)| m.contains(k))
            .map(|(n, _)| n.clone())
            .collect(),
        overrides: d.overrides.get(k).cloned(),
        left_off: d.left_off.get(k).cloned(),
        added_note_ids: Vec::new(),
    }
}

fn restore_snapshot(d: &mut UserData, k: &str, s: GameUndoSnapshot) {
    toggle_set(&mut d.favourites, k, s.favourite);
    toggle_set(&mut d.hidden, k, s.hidden);
    set_opt(&mut d.ratings, k.to_owned(), s.rating);
    set_opt(&mut d.play_status, k.to_owned(), s.play_status);
    set_opt(
        &mut d.status_history,
        k.to_owned(),
        (!s.status_history.is_empty()).then_some(s.status_history),
    );
    let want: BTreeSet<&str> = s.categories.iter().map(String::as_str).collect();
    for (name, members) in &mut d.categories {
        toggle_set(members, k, want.contains(name.as_str()));
    }
    set_opt(&mut d.overrides, k.to_owned(), s.overrides);
    set_opt(&mut d.left_off, k.to_owned(), s.left_off);
    if !s.added_note_ids.is_empty()
        && let Some(days) = d.journal.get_mut(k)
    {
        let drops: BTreeSet<&str> = s.added_note_ids.iter().map(String::as_str).collect();
        for list in days.values_mut() {
            list.retain(|e| !drops.contains(e.id.as_str()));
        }
        days.retain(|_, list| !list.is_empty());
    }
}

fn apply_metadata_patch(ov: &mut GameOverrides, m: &Map<String, Value>) {
    for (k, dst, cap) in [
        ("title", &mut ov.title, 240),
        ("sort_title", &mut ov.sort_title, 240),
        ("description", &mut ov.description, 4_000),
        ("developer", &mut ov.developer, 160),
        ("publisher", &mut ov.publisher, 160),
        ("release_date", &mut ov.release_date, 32),
        ("series", &mut ov.series, 160),
    ] {
        if let Some(v) = m.get(k) {
            *dst = v
                .as_str()
                .map(|s| safe_text(s, cap))
                .filter(|s| !s.is_empty());
        }
    }
    for (k, dst, cap) in [
        ("genres", &mut ov.genres, 16),
        ("themes", &mut ov.themes, 16),
        ("age_ratings", &mut ov.age_ratings, 8),
    ] {
        if let Some(v) = m.get(k) {
            *dst = v.as_array().map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| safe_text(s, 64))
                    .filter(|s| !s.is_empty())
                    .take(cap)
                    .collect()
            });
        }
    }
    if let Some(v) = m.get("critic_score") {
        ov.critic_score = v.as_u64().and_then(|n| u8::try_from(n).ok());
    }
    if let Some(a) = m.get("links").and_then(Value::as_array) {
        ov.links = a
            .iter()
            .filter_map(|l| GameLink::new(l.get("name")?.as_str()?, l.get("url")?.as_str()?))
            .take(12)
            .collect();
    }
}

pub(crate) fn valid_cat_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 64
        && !name.chars().any(char::is_control)
        && !name.starts_with(['/', '~'])
        && !name.contains(['\\', '@'])
        && !name.contains("://")
}

pub(crate) fn parse_game_id(key: &str) -> Result<GameId> {
    let (runner, app) = key.split_once(':').context("invalid game key")?;
    Ok(GameId::new(
        Runner::from_id(runner).with_context(|| format!("invalid runner '{runner}'"))?,
        app,
    ))
}
