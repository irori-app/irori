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

/// Pre-mutation state of a single game for exact rollback.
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

/// Typed rollback payloads persisted in `ExtensionUndoLedger`.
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

/// Persistent per-extension undo stack capped at [`MAX_UNDO_ENTRIES`] (10).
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
        let path = Self::path(ext_id);
        let ledger: LedgerFile = json_store::read(&path)?.unwrap_or_default();
        Ok(ledger
            .entries
            .into_iter()
            .rev()
            .map(|e| {
                json!({
                    "id": e.id,
                    "label": e.label,
                    "created_at_unix": e.created_at_unix,
                })
            })
            .collect())
    }

    pub fn pop(ext_id: &str, undo_id: Option<&str>) -> Result<Option<UndoEntry>> {
        let path = Self::path(ext_id);
        let mut ledger: LedgerFile = json_store::read(&path)?.unwrap_or_default();
        let entry = match undo_id {
            Some(target) => ledger
                .entries
                .iter()
                .position(|e| e.id == target)
                .map(|ix| ledger.entries.remove(ix)),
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
    snapshot: &UserData,
    lib: &LibrarySnapshot,
    scopes: &ExtensionScopes,
) -> Result<()> {
    for item in items {
        let (runner_id, app) = item.key.split_once(':').context("invalid game key")?;
        let runner = Runner::from_id(runner_id).context("invalid runner")?;
        let id = GameId::new(runner, app);
        let _game = lib
            .entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == item.key
                    && visible_with_scopes(g, snapshot, scopes, lib.hidden_locked)
            })
            .context("unavailable game")?;
        if item.status.is_some() {
            ensure!(scopes.write_status, "missing library.write.status");
        }
        if !item.add_categories.is_empty() || !item.remove_categories.is_empty() {
            ensure!(scopes.write_categories, "missing library.write.categories");
            for name in item.add_categories.iter().chain(&item.remove_categories) {
                ensure!(valid_cat_name(name), "invalid category name");
            }
        }
        if item.favourite.is_some() {
            ensure!(scopes.write_favourite, "missing library.write.favourite");
        }
        if let Some(stars) = item.rating {
            ensure!(scopes.write_rating, "missing library.write.rating");
            ensure!(stars <= crate::userdata::MAX_RATING, "invalid rating");
        }
        if item.hidden.is_some() {
            ensure!(scopes.write_hidden, "missing library.write.hidden");
            ensure!(
                !lib.hidden_locked,
                "cannot modify hidden games while hidden library is PIN-locked"
            );
        }
        if item.left_off.is_some() || item.note.is_some() {
            ensure!(scopes.write_notes, "missing library.write.notes");
        }
        if let Some(meta) = &item.metadata {
            ensure!(scopes.write_metadata, "missing library.write.metadata");
            if let Some(Some(score)) = meta.critic_score {
                ensure!(score <= 100, "critic_score must be 0..=100");
            }
        }
    }
    Ok(())
}

struct BatchApplyState<'a> {
    now: &'a str,
    today: chrono::NaiveDate,
    created_categories: &'a mut Vec<String>,
    changed_fields: &'a mut BTreeSet<&'static str>,
    status_changes: &'a mut Vec<Value>,
}

fn apply_single_batch_item(
    data: &mut UserData,
    item: &BatchItem,
    snap: &mut GameUndoSnapshot,
    st: &mut BatchApplyState<'_>,
) -> bool {
    let key = &item.key;
    let mut item_changed = false;

    if let Some(fav) = item.favourite {
        let c = if fav {
            data.favourites.insert(key.clone())
        } else {
            data.favourites.remove(key)
        };
        if c {
            item_changed = true;
            st.changed_fields.insert("favourite");
        }
    }
    if let Some(stars) = item.rating {
        let c = if stars == 0 {
            data.ratings.remove(key).is_some()
        } else {
            data.ratings.insert(key.clone(), stars) != Some(stars)
        };
        if c {
            item_changed = true;
            st.changed_fields.insert("rating");
        }
    }
    if let Some(hid) = item.hidden {
        let c = if hid {
            data.hidden.insert(key.clone())
        } else {
            data.hidden.remove(key)
        };
        if c {
            item_changed = true;
            st.changed_fields.insert("hidden");
        }
    }
    if let Some(next_status) = item.status {
        let prev = data.play_status.get(key).map(|r| r.status);
        if prev != next_status {
            match next_status {
                Some(status) => {
                    data.play_status.insert(
                        key.clone(),
                        PlayStatusRecord {
                            status,
                            since: st.now.to_owned(),
                        },
                    );
                }
                None => {
                    data.play_status.remove(key);
                }
            }
            let hist = data.status_history.entry(key.clone()).or_default();
            record_status(
                hist,
                StatusChange {
                    at: st.now.to_owned(),
                    status: next_status,
                },
            );
            item_changed = true;
            st.changed_fields.insert("status");
            st.status_changes
                .push(json!({ "key": key, "from": prev, "to": next_status }));
        }
    }
    for cat in &item.add_categories {
        if !data.categories.contains_key(cat) && data.categories.len() < 256 {
            st.created_categories.push(cat.clone());
        }
        if data
            .categories
            .entry(cat.clone())
            .or_default()
            .insert(key.clone())
        {
            item_changed = true;
            st.changed_fields.insert("categories");
        }
    }
    for cat in &item.remove_categories {
        if data
            .categories
            .get_mut(cat)
            .is_some_and(|set| set.remove(key))
        {
            item_changed = true;
            st.changed_fields.insert("categories");
        }
    }
    if let Some(lo) = &item.left_off {
        let next = lo.as_deref().and_then(|t| LeftOff::new(t, st.now));
        let c = match next {
            Some(v) => data.left_off.insert(key.clone(), v).is_none(),
            None => data.left_off.remove(key).is_some(),
        };
        if c {
            item_changed = true;
            st.changed_fields.insert("notes");
        }
    }
    if let Some(note_text) = &item.note {
        let cleaned = safe_text(note_text, 4_000);
        if !cleaned.is_empty() {
            let note_id = crate::journal::new_id();
            let entry = JournalEntry {
                id: note_id.clone(),
                text: cleaned,
                updated: st.now.to_owned(),
                ..Default::default()
            };
            data.journal
                .entry(key.clone())
                .or_default()
                .entry(st.today)
                .or_default()
                .push(entry);
            snap.added_note_ids.push(note_id);
            item_changed = true;
            st.changed_fields.insert("notes");
        }
    }
    if let Some(meta) = &item.metadata {
        let mut ov = data.overrides.get(key).cloned().unwrap_or_default();
        let before_ov = ov.clone();
        apply_metadata_patch(&mut ov, meta);
        if ov != before_ov {
            if ov.is_empty() {
                data.overrides.remove(key);
            } else {
                data.overrides.insert(key.clone(), ov);
            }
            item_changed = true;
            st.changed_fields.insert("metadata");
        }
    }
    item_changed
}

/// Apply a scoped batch edit, record an atomic undo entry, and return changed metadata.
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

    let snapshot = userdata.snapshot();
    validate_batch_items(&req.items, &snapshot, lib, scopes)?;

    let now = util::now_rfc3339();
    let today = chrono::Utc::now().date_naive();
    let mut before_map: BTreeMap<String, GameUndoSnapshot> = BTreeMap::new();
    let mut created_categories: Vec<String> = Vec::new();
    let mut touched_keys: BTreeSet<String> = BTreeSet::new();
    let mut changed_fields: BTreeSet<&'static str> = BTreeSet::new();
    let mut status_changes: Vec<Value> = Vec::new();
    let mut any_changed = false;

    userdata.update_if(None, |data| {
        let mut st = BatchApplyState {
            now: &now,
            today,
            created_categories: &mut created_categories,
            changed_fields: &mut changed_fields,
            status_changes: &mut status_changes,
        };
        for item in &req.items {
            let snap = before_map
                .entry(item.key.clone())
                .or_insert_with(|| capture_game_snapshot(data, &item.key));
            if apply_single_batch_item(data, item, snap, &mut st) {
                any_changed = true;
                touched_keys.insert(item.key.clone());
            }
        }
        any_changed
    });

    let undo_id = if any_changed {
        before_map.retain(|k, _| touched_keys.contains(k));
        let label = req
            .label
            .unwrap_or_else(|| format!("Batch edit ({} games)", touched_keys.len()));
        Some(ExtensionUndoLedger::push(
            ext_id,
            label,
            UndoKind::BatchEdit {
                before: before_map,
                created_categories,
            },
        )?)
    } else {
        None
    };

    Ok(json!({
        "changed": touched_keys.len(),
        "undo_id": undo_id,
        "touched_keys": touched_keys.into_iter().collect::<Vec<_>>(),
        "changed_fields": changed_fields.into_iter().collect::<Vec<_>>(),
        "status_changes": status_changes,
    }))
}

/// Undo a previously recorded operation from `ext_id`'s [`ExtensionUndoLedger`].
pub(crate) fn undo(userdata: &UserDataService, ext_id: &str, params: Value) -> Result<Value> {
    let undo_id = params.get("undo_id").and_then(Value::as_str);
    let Some(entry) = ExtensionUndoLedger::pop(ext_id, undo_id)? else {
        return Ok(json!({ "undone": false }));
    };
    let label = entry.label.clone();
    let entry_id = entry.id.clone();

    match entry.kind {
        UndoKind::BatchEdit {
            before,
            created_categories,
        } => {
            userdata.update(None, |data| {
                for (key, snap) in before {
                    restore_game_snapshot(data, &key, snap);
                }
                for cat in created_categories {
                    if data.categories.get(&cat).is_some_and(BTreeSet::is_empty) {
                        data.categories.remove(&cat);
                    }
                }
            });
        }
        UndoKind::CategoryCreate { name } => {
            userdata.update(None, |data| {
                data.categories.remove(&name);
                data.category_looks.remove(&name);
            });
        }
        UndoKind::CategoryRename { from, to } => {
            userdata.update(None, |data| {
                if let Some(members) = data.categories.remove(&to) {
                    data.categories.insert(from.clone(), members);
                }
                if let Some(look) = data.category_looks.remove(&to) {
                    data.category_looks.insert(from, look);
                }
            });
        }
        UndoKind::CategoryDelete {
            name,
            members,
            look,
        } => {
            userdata.update(None, |data| {
                data.categories.insert(name.clone(), members);
                if let Some(l) = look {
                    data.category_looks.insert(name, l);
                }
            });
        }
        UndoKind::SmartCategoryCreate { id } => {
            userdata.update(None, |data| {
                data.smart_categories.remove(&id);
            });
        }
        UndoKind::SmartCategoryDelete { id, category } => {
            userdata.update(None, |data| {
                data.smart_categories.insert(id, category);
            });
        }
        UndoKind::SessionsImport {
            manual_ids,
            playtime_before,
        } => {
            let remove_set: BTreeSet<String> = manual_ids.into_iter().collect();
            let mut all = crate::sessions::read_all();
            all.retain(|s| {
                s.manual_id
                    .as_deref()
                    .is_none_or(|id| !remove_set.contains(id))
            });
            crate::sessions::replace_all(&all)?;
            userdata.update(None, |data| {
                for (key, prev) in playtime_before {
                    match prev {
                        Some(rec) => {
                            data.playtime.insert(key, rec);
                        }
                        None => {
                            data.playtime.remove(&key);
                        }
                    }
                }
            });
        }
        UndoKind::AchievementsSet { before } => {
            super::live_achievements::restore_ext_sets(ext_id, before)?;
        }
    }

    Ok(json!({
        "undone": true,
        "id": entry_id,
        "label": label,
    }))
}

fn capture_game_snapshot(data: &UserData, key: &str) -> GameUndoSnapshot {
    GameUndoSnapshot {
        favourite: data.favourites.contains(key),
        hidden: data.hidden.contains(key),
        rating: data.ratings.get(key).copied(),
        play_status: data.play_status.get(key).cloned(),
        status_history: data.status_history.get(key).cloned().unwrap_or_default(),
        categories: data
            .categories
            .iter()
            .filter(|(_, m)| m.contains(key))
            .map(|(n, _)| n.clone())
            .collect(),
        overrides: data.overrides.get(key).cloned(),
        left_off: data.left_off.get(key).cloned(),
        added_note_ids: Vec::new(),
    }
}

fn restore_game_snapshot(data: &mut UserData, key: &str, snap: GameUndoSnapshot) {
    if snap.favourite {
        data.favourites.insert(key.to_owned());
    } else {
        data.favourites.remove(key);
    }
    if snap.hidden {
        data.hidden.insert(key.to_owned());
    } else {
        data.hidden.remove(key);
    }
    match snap.rating {
        Some(r) => {
            data.ratings.insert(key.to_owned(), r);
        }
        None => {
            data.ratings.remove(key);
        }
    }
    match snap.play_status {
        Some(ps) => {
            data.play_status.insert(key.to_owned(), ps);
        }
        None => {
            data.play_status.remove(key);
        }
    }
    if snap.status_history.is_empty() {
        data.status_history.remove(key);
    } else {
        data.status_history
            .insert(key.to_owned(), snap.status_history);
    }
    let desired: BTreeSet<&str> = snap.categories.iter().map(String::as_str).collect();
    for (name, members) in &mut data.categories {
        if desired.contains(name.as_str()) {
            members.insert(key.to_owned());
        } else {
            members.remove(key);
        }
    }
    match snap.overrides {
        Some(ov) => {
            data.overrides.insert(key.to_owned(), ov);
        }
        None => {
            data.overrides.remove(key);
        }
    }
    match snap.left_off {
        Some(lo) => {
            data.left_off.insert(key.to_owned(), lo);
        }
        None => {
            data.left_off.remove(key);
        }
    }
    if !snap.added_note_ids.is_empty()
        && let Some(days) = data.journal.get_mut(key)
    {
        let drop_ids: BTreeSet<&str> = snap.added_note_ids.iter().map(String::as_str).collect();
        for list in days.values_mut() {
            list.retain(|e| !drop_ids.contains(e.id.as_str()));
        }
        days.retain(|_, list| !list.is_empty());
    }
}

fn apply_metadata_patch(ov: &mut GameOverrides, m: &MetadataPatch) {
    let opt_str = |v: &Option<String>, cap: usize| {
        v.as_deref()
            .map(|s| safe_text(s, cap))
            .filter(|s| !s.is_empty())
    };
    let opt_vec = |v: &Option<Vec<String>>, cap: usize| {
        v.as_ref().map(|list| {
            list.iter()
                .map(|s| safe_text(s, 64))
                .filter(|s| !s.is_empty())
                .take(cap)
                .collect::<Vec<_>>()
        })
    };
    if let Some(v) = &m.title {
        ov.title = opt_str(v, 240);
    }
    if let Some(v) = &m.sort_title {
        ov.sort_title = opt_str(v, 240);
    }
    if let Some(v) = &m.description {
        ov.description = opt_str(v, 4_000);
    }
    if let Some(v) = &m.developer {
        ov.developer = opt_str(v, 160);
    }
    if let Some(v) = &m.publisher {
        ov.publisher = opt_str(v, 160);
    }
    if let Some(v) = &m.genres {
        ov.genres = opt_vec(v, 16);
    }
    if let Some(v) = &m.release_date {
        ov.release_date = opt_str(v, 32);
    }
    if let Some(v) = &m.series {
        ov.series = opt_str(v, 160);
    }
    if let Some(v) = &m.themes {
        ov.themes = opt_vec(v, 16);
    }
    if let Some(v) = &m.critic_score {
        ov.critic_score = *v;
    }
    if let Some(v) = &m.age_ratings {
        ov.age_ratings = opt_vec(v, 8);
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
        bail!("invalid runner '{runner}'");
    };
    Ok(GameId::new(r, app))
}
