//! Transactional batch library edits (`host.library.apply_batch`) and
//! persistent 10-entry per-extension undo ledger (`<config>/extensions/<ext_id>/undo.json`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::game::{GameLink, GameOverrides, PlaytimeRecord};
use irori_core::{GameId, Paths, Runner, paths::sanitize, util};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::journal::{JournalEntry, LeftOff};
use crate::play_status::{PlayStatus, PlayStatusRecord, StatusChange, record as record_status};
use crate::smart_categories::{CategoryLook, SmartCategory};
use crate::{LibrarySnapshot, UserData, UserDataService};

use super::query::visible_with_scopes;
use super::{ExtensionScopes, safe_text};

pub const MAX_UNDO_ENTRIES: usize = 10;
pub const MAX_BATCH_ITEMS: usize = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct GameUndoSnapshot {
    pub favourite: bool,
    pub hidden: bool,
    pub rating: Option<u8>,
    pub play_status: Option<PlayStatusRecord>,
    pub status_history: Vec<StatusChange>,
    pub categories: Vec<String>,
    pub overrides: Option<GameOverrides>,
    pub left_off: Option<LeftOff>,
    #[serde(default)]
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
        category: SmartCategory,
    },
    SessionsImport {
        manual_ids: Vec<String>,
        playtime_before: BTreeMap<String, Option<PlaytimeRecord>>,
    },
    AchievementsSet {
        before: BTreeMap<String, Option<super::live_achievements::ExtGameAchievements>>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct UndoEntry {
    pub id: String,
    pub label: String,
    pub created_at_unix: u64,
    pub kind: UndoKind,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LedgerFile {
    #[serde(default)]
    entries: Vec<UndoEntry>,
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
        let mut ledger: LedgerFile = json_store::read(&path)?.unwrap_or_default();
        let id = uuid::Uuid::new_v4().simple().to_string();
        ledger.entries.push(UndoEntry {
            id: id.clone(),
            label: safe_text(&label.into(), 120),
            created_at_unix: util::unix_now(),
            kind,
        });
        while ledger.entries.len() > MAX_UNDO_ENTRIES {
            ledger.entries.remove(0);
        }
        json_store::write(&path, &ledger)?;
        Ok(id)
    }

    pub fn list(ext_id: &str) -> Result<Vec<Value>> {
        let ledger: LedgerFile = json_store::read(&Self::path(ext_id))?.unwrap_or_default();
        Ok(ledger
            .entries
            .into_iter()
            .rev()
            .map(|e| json!({ "id": e.id, "label": e.label, "created_at_unix": e.created_at_unix }))
            .collect())
    }

    pub fn pop(ext_id: &str, undo_id: Option<&str>) -> Result<Option<UndoEntry>> {
        let path = Self::path(ext_id);
        let mut ledger: LedgerFile = json_store::read(&path)?.unwrap_or_default();
        let entry = match undo_id {
            Some(t) => ledger
                .entries
                .iter()
                .position(|e| e.id == t)
                .map(|i| ledger.entries.remove(i)),
            None => ledger.entries.pop(),
        };
        if entry.is_some() {
            json_store::write(&path, &ledger)?;
        }
        Ok(entry)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchRequest {
    #[serde(default)]
    label: Option<String>,
    items: Vec<BatchItem>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchItem {
    key: String,
    #[serde(default)]
    status: Option<Option<PlayStatus>>,
    #[serde(default)]
    add_categories: Vec<String>,
    #[serde(default)]
    remove_categories: Vec<String>,
    #[serde(default)]
    favourite: Option<bool>,
    #[serde(default)]
    rating: Option<u8>,
    #[serde(default)]
    hidden: Option<bool>,
    #[serde(default)]
    left_off: Option<Option<String>>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    metadata: Option<MetadataPatch>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct MetadataPatch {
    title: Option<Option<String>>,
    sort_title: Option<Option<String>>,
    description: Option<Option<String>>,
    developer: Option<Option<String>>,
    publisher: Option<Option<String>>,
    genres: Option<Option<Vec<String>>>,
    release_date: Option<Option<String>>,
    series: Option<Option<String>>,
    themes: Option<Option<Vec<String>>>,
    critic_score: Option<Option<u8>>,
    age_ratings: Option<Option<Vec<String>>>,
    links: Option<Vec<LinkInput>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkInput {
    name: String,
    url: String,
}

fn validate_batch_items(
    items: &[BatchItem],
    snap: &UserData,
    lib: &LibrarySnapshot,
    s: &ExtensionScopes,
) -> Result<()> {
    for it in items {
        let id = parse_game_id(&it.key)?;
        lib.entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == it.key && visible_with_scopes(g, snap, s, lib.hidden_locked)
            })
            .context("unavailable game")?;
        ensure!(
            it.status.is_none() || s.write_status,
            "missing library.write.status"
        );
        if !it.add_categories.is_empty() || !it.remove_categories.is_empty() {
            ensure!(s.write_categories, "missing library.write.categories");
            for c in it.add_categories.iter().chain(&it.remove_categories) {
                ensure!(valid_cat_name(c), "invalid category name");
            }
        }
        ensure!(
            it.favourite.is_none() || s.write_favourite,
            "missing library.write.favourite"
        );
        if let Some(r) = it.rating {
            ensure!(s.write_rating, "missing library.write.rating");
            ensure!(r <= crate::userdata::MAX_RATING, "invalid rating");
        }
        if it.hidden.is_some() {
            ensure!(s.write_hidden, "missing library.write.hidden");
            ensure!(!lib.hidden_locked, "hidden library is PIN-locked");
        }
        ensure!(
            (it.left_off.is_none() && it.note.is_none()) || s.write_notes,
            "missing library.write.notes"
        );
        if let Some(m) = &it.metadata {
            ensure!(s.write_metadata, "missing library.write.metadata");
            ensure!(
                m.critic_score.flatten().is_none_or(|v| v <= 100),
                "critic_score must be 0..=100"
            );
        }
    }
    Ok(())
}

struct BatchState<'a> {
    now: &'a str,
    today: chrono::NaiveDate,
    created_cats: &'a mut Vec<String>,
    fields: &'a mut BTreeSet<&'static str>,
    statuses: &'a mut Vec<Value>,
}

fn apply_item(
    data: &mut UserData,
    it: &BatchItem,
    snap: &mut GameUndoSnapshot,
    st: &mut BatchState<'_>,
) -> bool {
    let k = &it.key;
    let mut hit = false;
    let mut mark = |f: &'static str, ok: bool| {
        if ok {
            hit = true;
            st.fields.insert(f);
        }
    };

    if let Some(fav) = it.favourite {
        mark(
            "favourite",
            if fav {
                data.favourites.insert(k.clone())
            } else {
                data.favourites.remove(k)
            },
        );
    }
    if let Some(r) = it.rating {
        mark(
            "rating",
            if r == 0 {
                data.ratings.remove(k).is_some()
            } else {
                data.ratings.insert(k.clone(), r) != Some(r)
            },
        );
    }
    if let Some(hid) = it.hidden {
        mark(
            "hidden",
            if hid {
                data.hidden.insert(k.clone())
            } else {
                data.hidden.remove(k)
            },
        );
    }
    if let Some(next) = it.status {
        let prev = data.play_status.get(k).map(|r| r.status);
        if prev != next {
            match next {
                Some(s) => {
                    data.play_status.insert(
                        k.clone(),
                        PlayStatusRecord {
                            status: s,
                            since: st.now.to_owned(),
                        },
                    );
                }
                None => {
                    data.play_status.remove(k);
                }
            }
            record_status(
                data.status_history.entry(k.clone()).or_default(),
                StatusChange {
                    at: st.now.to_owned(),
                    status: next,
                },
            );
            st.statuses
                .push(json!({ "key": k, "from": prev, "to": next }));
            mark("status", true);
        }
    }
    for cat in &it.add_categories {
        if !data.categories.contains_key(cat) && data.categories.len() < 256 {
            st.created_cats.push(cat.clone());
        }
        mark(
            "categories",
            data.categories
                .entry(cat.clone())
                .or_default()
                .insert(k.clone()),
        );
    }
    for cat in &it.remove_categories {
        mark(
            "categories",
            data.categories.get_mut(cat).is_some_and(|s| s.remove(k)),
        );
    }
    if let Some(lo) = &it.left_off {
        let c = match lo.as_deref().and_then(|t| LeftOff::new(t, st.now)) {
            Some(v) => data.left_off.insert(k.clone(), v).is_none(),
            None => data.left_off.remove(k).is_some(),
        };
        mark("notes", c);
    }
    if let Some(txt) = &it.note {
        let cleaned = safe_text(txt, 4_000);
        if !cleaned.is_empty() {
            let nid = crate::journal::new_id();
            data.journal
                .entry(k.clone())
                .or_default()
                .entry(st.today)
                .or_default()
                .push(JournalEntry {
                    id: nid.clone(),
                    text: cleaned,
                    updated: st.now.to_owned(),
                    ..Default::default()
                });
            snap.added_note_ids.push(nid);
            mark("notes", true);
        }
    }
    if let Some(meta) = &it.metadata {
        let mut ov = data.overrides.get(k).cloned().unwrap_or_default();
        let before = ov.clone();
        apply_metadata_patch(&mut ov, meta);
        if ov != before {
            if ov.is_empty() {
                data.overrides.remove(k);
            } else {
                data.overrides.insert(k.clone(), ov);
            }
            mark("metadata", true);
        }
    }
    hit
}

pub(crate) fn apply_batch(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let req: BatchRequest = serde_json::from_value(params)?;
    ensure!(
        (1..=MAX_BATCH_ITEMS).contains(&req.items.len()),
        "apply_batch requires 1..={MAX_BATCH_ITEMS} items"
    );
    validate_batch_items(&req.items, &userdata.snapshot(), lib, scopes)?;

    let (now, today) = (util::now_rfc3339(), chrono::Utc::now().date_naive());
    let (mut before, mut created_cats, mut touched, mut fields, mut statuses) = (
        BTreeMap::new(),
        Vec::new(),
        BTreeSet::new(),
        BTreeSet::new(),
        Vec::new(),
    );

    userdata.update_if(None, |data| {
        let mut st = BatchState {
            now: &now,
            today,
            created_cats: &mut created_cats,
            fields: &mut fields,
            statuses: &mut statuses,
        };
        for item in &req.items {
            let snap = before
                .entry(item.key.clone())
                .or_insert_with(|| capture_snapshot(data, &item.key));
            if apply_item(data, item, snap, &mut st) {
                touched.insert(item.key.clone());
            }
        }
        !touched.is_empty()
    });

    let undo_id = (!touched.is_empty())
        .then(|| {
            before.retain(|k, _| touched.contains(k));
            let label = req
                .label
                .unwrap_or_else(|| format!("Batch edit ({} games)", touched.len()));
            ExtensionUndoLedger::push(
                ext_id,
                label,
                UndoKind::BatchEdit {
                    before,
                    created_categories: created_cats,
                },
            )
        })
        .transpose()?;

    Ok(json!({
        "changed": touched.len(),
        "undo_id": undo_id,
        "touched_keys": touched.into_iter().collect::<Vec<_>>(),
        "changed_fields": fields.into_iter().collect::<Vec<_>>(),
        "status_changes": statuses,
    }))
}

pub(crate) fn undo(userdata: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let Some(entry) =
        ExtensionUndoLedger::pop(ext_id, params.get("undo_id").and_then(Value::as_str))?
    else {
        return Ok(json!({ "undone": false }));
    };
    let (entry_id, label) = (entry.id, entry.label);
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
            d.smart_categories.insert(id, category);
        }),
        UndoKind::SessionsImport {
            manual_ids,
            playtime_before,
        } => {
            let drop_set: BTreeSet<String> = manual_ids.into_iter().collect();
            let mut all = crate::sessions::read_all();
            all.retain(|s| {
                s.manual_id
                    .as_deref()
                    .is_none_or(|id| !drop_set.contains(id))
            });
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
    }
    Ok(json!({ "undone": true, "id": entry_id, "label": label }))
}

fn set_opt<V>(map: &mut BTreeMap<String, V>, key: String, val: Option<V>) {
    match val {
        Some(v) => {
            map.insert(key, v);
        }
        None => {
            map.remove(&key);
        }
    }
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
    if s.favourite {
        d.favourites.insert(k.to_owned());
    } else {
        d.favourites.remove(k);
    }
    if s.hidden {
        d.hidden.insert(k.to_owned());
    } else {
        d.hidden.remove(k);
    }
    set_opt(&mut d.ratings, k.to_owned(), s.rating);
    set_opt(&mut d.play_status, k.to_owned(), s.play_status);
    set_opt(
        &mut d.status_history,
        k.to_owned(),
        (!s.status_history.is_empty()).then_some(s.status_history),
    );
    let want: BTreeSet<&str> = s.categories.iter().map(String::as_str).collect();
    for (name, members) in &mut d.categories {
        if want.contains(name.as_str()) {
            members.insert(k.to_owned());
        } else {
            members.remove(k);
        }
    }
    set_opt(&mut d.overrides, k.to_owned(), s.overrides);
    set_opt(&mut d.left_off, k.to_owned(), s.left_off);
    if !s.added_note_ids.is_empty()
        && let Some(days) = d.journal.get_mut(k)
    {
        let drop_ids: BTreeSet<&str> = s.added_note_ids.iter().map(String::as_str).collect();
        for list in days.values_mut() {
            list.retain(|e| !drop_ids.contains(e.id.as_str()));
        }
        days.retain(|_, list| !list.is_empty());
    }
}

fn apply_metadata_patch(ov: &mut GameOverrides, m: &MetadataPatch) {
    let os = |v: &Option<String>, cap: usize| {
        v.as_deref()
            .map(|s| safe_text(s, cap))
            .filter(|s| !s.is_empty())
    };
    let ov_vec = |v: &Option<Vec<String>>, cap: usize| {
        v.as_ref().map(|l| {
            l.iter()
                .map(|s| safe_text(s, 64))
                .filter(|s| !s.is_empty())
                .take(cap)
                .collect::<Vec<_>>()
        })
    };
    if let Some(v) = &m.title {
        ov.title = os(v, 240);
    }
    if let Some(v) = &m.sort_title {
        ov.sort_title = os(v, 240);
    }
    if let Some(v) = &m.description {
        ov.description = os(v, 4_000);
    }
    if let Some(v) = &m.developer {
        ov.developer = os(v, 160);
    }
    if let Some(v) = &m.publisher {
        ov.publisher = os(v, 160);
    }
    if let Some(v) = &m.genres {
        ov.genres = ov_vec(v, 16);
    }
    if let Some(v) = &m.release_date {
        ov.release_date = os(v, 32);
    }
    if let Some(v) = &m.series {
        ov.series = os(v, 160);
    }
    if let Some(v) = &m.themes {
        ov.themes = ov_vec(v, 16);
    }
    if let Some(v) = &m.critic_score {
        ov.critic_score = *v;
    }
    if let Some(v) = &m.age_ratings {
        ov.age_ratings = ov_vec(v, 8);
    }
    if let Some(links) = &m.links {
        ov.links = links
            .iter()
            .filter_map(|l| GameLink::new(&l.name, &l.url))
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
    let Some(r) = Runner::from_id(runner) else {
        bail!("invalid runner '{runner}'")
    };
    Ok(GameId::new(r, app))
}
