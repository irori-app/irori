//! Importing and optionally auto-syncing Steam favourites and manual
//! collections from Steam's local `cloudstorage` files (and Steam Client
//! Library cache when available) into Irori favourites and manual categories.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{Event, GameId, Notice, NoticeLevel, Paths, Runner, Store as _, json_store};
use irori_services::Backend;
use irori_steam::SteamStore;
use irori_ui::deals_steam_hooks::{
    SteamCollectionsRemoveSummary, SteamCollectionsSelection, SteamCollectionsSyncSnapshot,
};
use irori_ui::hooks::SteamCollectionsImportSummary;
use serde::{Deserialize, Serialize};

/// Serializes reads and writes of `state/steam-collections-sync.json`.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Per-machine record of Steam favourites and manual collection memberships
/// already imported, plus user-excluded items so auto-sync does not re-add
/// collections the user unchecked during import or removed in bulk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SyncState {
    favourites: BTreeSet<String>,
    collections: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    excluded_collections: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    exclude_favourites: bool,
}

fn state_path() -> PathBuf {
    Paths::get().state_dir().join("steam-collections-sync.json")
}

/// Update `state` against what Steam currently reports (`raw_*`) and what is
/// present in Irori's Steam library (`filtered_*`), returning the favourites
/// and manual collections to merge.
///
/// When `only_new` is true (auto-sync), items already recorded in `state` are
/// skipped so removals made in Irori stick. Items removed in Steam are pruned
/// from `state` so re-adding them in Steam imports them again.
fn select_for_import(
    state: &mut SyncState,
    raw_favourites: &BTreeSet<String>,
    filtered_favourites: &BTreeSet<String>,
    raw_collections: &BTreeMap<String, BTreeSet<String>>,
    filtered_collections: &BTreeMap<String, BTreeSet<String>>,
    only_new: bool,
) -> (Vec<GameId>, BTreeMap<String, Vec<GameId>>) {
    state.favourites.retain(|id| raw_favourites.contains(id));
    state.collections.retain(|name, ids| {
        if let Some(raw_ids) = raw_collections.get(name) {
            ids.retain(|id| raw_ids.contains(id));
            !ids.is_empty()
        } else {
            false
        }
    });

    let mut fav_out = Vec::new();
    if !(only_new && state.exclude_favourites) {
        for id in filtered_favourites {
            if !only_new || !state.favourites.contains(id) {
                fav_out.push(GameId::new(Runner::Steam, id.as_str()));
            }
            state.favourites.insert(id.clone());
        }
    }

    let mut col_out: BTreeMap<String, Vec<GameId>> = BTreeMap::new();
    for (name, ids) in filtered_collections {
        if only_new && state.excluded_collections.contains(name) {
            continue;
        }
        let seen = state.collections.entry(name.clone()).or_default();
        let chosen: Vec<GameId> = ids
            .iter()
            .filter(|id| !only_new || !seen.contains(*id))
            .map(|id| GameId::new(Runner::Steam, id.as_str()))
            .collect();
        seen.extend(ids.iter().cloned());
        if !chosen.is_empty() {
            col_out.insert(name.clone(), chosen);
        }
        if seen.is_empty() {
            state.collections.remove(name);
        }
    }

    (fav_out, col_out)
}

/// Snapshot currently imported and excluded Steam collections/favourites for the UI.
pub(crate) async fn sync_snapshot(backend: &Backend) -> SteamCollectionsSyncSnapshot {
    let _guard = LOCK.lock().await;
    let path = state_path();
    let state: SyncState =
        irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
            .await
            .unwrap_or_default();
    let user = backend.userdata.snapshot();
    let imported_favourites = state
        .favourites
        .iter()
        .filter(|id| {
            user.favourites
                .contains(&GameId::new(Runner::Steam, id.as_str()).key())
        })
        .count();
    let mut imported_collections: Vec<(String, usize)> = state
        .collections
        .iter()
        .filter_map(|(name, ids)| {
            let active = user
                .categories
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, set)| {
                    ids.iter()
                        .filter(|id| set.contains(&GameId::new(Runner::Steam, id.as_str()).key()))
                        .count()
                })
                .unwrap_or(0);
            (active > 0).then(|| (name.clone(), active))
        })
        .collect();
    imported_collections.sort_by_key(|a| a.0.to_lowercase());
    SteamCollectionsSyncSnapshot {
        imported_favourites,
        imported_collections,
        excluded_favourites: state.exclude_favourites,
        excluded_collections: state.excluded_collections,
    }
}

/// Import a user-chosen subset of Steam favourites and manual collections.
/// Unchecked items present in Steam are recorded as excluded so auto-sync skips
/// them, while explicitly checked items are removed from the exclusion list.
pub(crate) async fn import_selected(
    backend: &Backend,
    steam: &SteamStore,
    selection: SteamCollectionsSelection,
) -> Result<SteamCollectionsImportSummary> {
    let data = steam.collections().await?;
    if !data.known {
        return Ok(SteamCollectionsImportSummary {
            known: false,
            ..Default::default()
        });
    }

    let mut filtered_favourites = BTreeSet::new();
    let mut unlisted_favourites = 0usize;
    for app_id in &data.favourites {
        if steam.game(app_id).is_some() {
            filtered_favourites.insert(app_id.clone());
        } else {
            unlisted_favourites += 1;
        }
    }

    let mut all_listed_collections: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, ids) in &data.collections {
        let listed: BTreeSet<String> = ids
            .iter()
            .filter(|id| steam.game(id).is_some())
            .cloned()
            .collect();
        if !listed.is_empty() {
            all_listed_collections.insert(name.clone(), listed);
        }
    }

    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state: SyncState = irori_core::task::spawn_blocking({
        let path = path.clone();
        move || json_store::read_or_default(&path)
    })
    .await
    .unwrap_or_default();
    let before = state.clone();

    if !filtered_favourites.is_empty() {
        state.exclude_favourites = !selection.favourites;
    }
    for name in all_listed_collections.keys() {
        if selection.collections.contains(name) {
            state.excluded_collections.remove(name);
        } else {
            state.excluded_collections.insert(name.clone());
        }
    }

    let chosen_favs = if selection.favourites {
        filtered_favourites
    } else {
        BTreeSet::new()
    };
    let chosen_cols: BTreeMap<String, BTreeSet<String>> = all_listed_collections
        .into_iter()
        .filter(|(name, _)| selection.collections.contains(name))
        .collect();

    let (fav_ids, col_ids) = select_for_import(
        &mut state,
        &data.favourites,
        &chosen_favs,
        &data.collections,
        &chosen_cols,
        false,
    );

    let merged = if fav_ids.is_empty() && col_ids.is_empty() {
        Default::default()
    } else {
        backend
            .userdata
            .merge_collections_and_favourites(&fav_ids, &col_ids)
    };

    if state != before {
        let write_result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await;
        if let Ok(Err(e)) = write_result {
            tracing::warn!("saving Steam collections sync state: {e:#}");
        }
    }

    Ok(SteamCollectionsImportSummary {
        known: true,
        favourites_added: merged.favourites_added,
        collections_added: merged.collections_added,
        collections_extended: merged.collections_extended,
        collections_skipped: merged.collections_skipped,
        unlisted_favourites,
    })
}

/// Safely remove selected previously-imported Steam collections/favourites and
/// add them to the exclusion list so auto-sync will not bring them back.
pub(crate) async fn remove_imported(
    backend: &Backend,
    selection: SteamCollectionsSelection,
) -> Result<SteamCollectionsRemoveSummary> {
    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state: SyncState = irori_core::task::spawn_blocking({
        let path = path.clone();
        move || json_store::read_or_default(&path)
    })
    .await
    .unwrap_or_default();

    let fav_ids: Vec<GameId> = if selection.favourites {
        state.exclude_favourites = true;
        std::mem::take(&mut state.favourites)
            .into_iter()
            .map(|id| GameId::new(Runner::Steam, id))
            .collect()
    } else {
        Vec::new()
    };

    let mut col_ids: BTreeMap<String, Vec<GameId>> = BTreeMap::new();
    for name in &selection.collections {
        state.excluded_collections.insert(name.clone());
        if let Some(ids) = state.collections.remove(name) {
            col_ids.insert(
                name.clone(),
                ids.into_iter()
                    .map(|id| GameId::new(Runner::Steam, id))
                    .collect(),
            );
        }
    }

    let removed = if fav_ids.is_empty() && col_ids.is_empty() {
        Default::default()
    } else {
        backend
            .userdata
            .remove_imported_collections_and_favourites(&fav_ids, &col_ids)
    };

    let write_result =
        irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await;
    if let Ok(Err(e)) = write_result {
        tracing::warn!("saving Steam collections sync state after removal: {e:#}");
    }

    Ok(SteamCollectionsRemoveSummary {
        favourites_removed: removed.favourites_removed,
        collections_deleted: removed.collections_deleted,
        collections_trimmed: removed.collections_trimmed,
    })
}

/// Import Steam favourites and manual collections into `backend.userdata`.
///
/// When `only_new` is false (manual import), every listed Steam favourite and
/// manual collection is merged additively. When `only_new` is true (auto-sync),
/// only items not previously imported are merged.
pub(crate) async fn import(
    backend: &Backend,
    steam: &SteamStore,
    only_new: bool,
) -> Result<SteamCollectionsImportSummary> {
    let data = steam.collections().await?;
    if !data.known {
        return Ok(SteamCollectionsImportSummary {
            known: false,
            ..Default::default()
        });
    }

    let mut filtered_favourites = BTreeSet::new();
    let mut unlisted_favourites = 0usize;
    for app_id in &data.favourites {
        if steam.game(app_id).is_some() {
            filtered_favourites.insert(app_id.clone());
        } else {
            unlisted_favourites += 1;
        }
    }

    let mut filtered_collections: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, ids) in &data.collections {
        let listed: BTreeSet<String> = ids
            .iter()
            .filter(|id| steam.game(id).is_some())
            .cloned()
            .collect();
        if !listed.is_empty() {
            filtered_collections.insert(name.clone(), listed);
        }
    }

    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state: SyncState = irori_core::task::spawn_blocking({
        let path = path.clone();
        move || json_store::read_or_default(&path)
    })
    .await
    .unwrap_or_default();
    let before = state.clone();

    let (fav_ids, col_ids) = select_for_import(
        &mut state,
        &data.favourites,
        &filtered_favourites,
        &data.collections,
        &filtered_collections,
        only_new,
    );

    let merged = if fav_ids.is_empty() && col_ids.is_empty() {
        Default::default()
    } else {
        backend
            .userdata
            .merge_collections_and_favourites(&fav_ids, &col_ids)
    };

    if state != before {
        let write_result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &state)).await;
        if let Ok(Err(e)) = write_result {
            tracing::warn!("saving Steam collections sync state: {e:#}");
        }
    }

    Ok(SteamCollectionsImportSummary {
        known: true,
        favourites_added: merged.favourites_added,
        collections_added: merged.collections_added,
        collections_extended: merged.collections_extended,
        collections_skipped: merged.collections_skipped,
        unlisted_favourites,
    })
}

/// Listen for Steam library changes and setting toggles, syncing new Steam
/// favourites and manual collections whenever `steam_sync_collections` is on.
/// Event-driven via `EventBus` (backed by `library_watch` filesystem events),
/// with no polling loop.
pub(crate) fn start_auto_sync(backend: Backend, steam: Arc<SteamStore>) {
    let b = backend.clone();
    backend.spawn(async move {
        let mut events = b.subscribe();
        let mut enabled = b.settings.app().steam_sync_collections;
        if enabled {
            run_auto_sync_once(&b, &steam).await;
        }
        loop {
            match events.recv().await {
                Ok(Event::SettingsChanged) => {
                    let now = b.settings.app().steam_sync_collections;
                    let turned_on = now && !enabled;
                    enabled = now;
                    if turned_on {
                        run_auto_sync_once(&b, &steam).await;
                    }
                }
                Ok(Event::LibraryChanged(Runner::Steam)) => {
                    enabled = b.settings.app().steam_sync_collections;
                    if enabled {
                        run_auto_sync_once(&b, &steam).await;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    enabled = b.settings.app().steam_sync_collections;
                    if enabled {
                        run_auto_sync_once(&b, &steam).await;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                _ => {}
            }
        }
    });
}

async fn run_auto_sync_once(backend: &Backend, steam: &SteamStore) {
    match import(backend, steam, true).await {
        Ok(s)
            if s.known
                && (s.favourites_added > 0
                    || s.collections_added > 0
                    || s.collections_extended > 0) =>
        {
            let favs = s.favourites_added.to_string();
            let cols = (s.collections_added + s.collections_extended).to_string();
            backend.bus.notice(
                Notice::new(NoticeLevel::Info, "Updated from Steam")
                    .message(format!("{favs} favourites, {cols} collections"))
                    .keys(
                        "shell.notice.steam_collections_title",
                        Some("shell.notice.steam_collections_message"),
                        &[("favourites", &favs), ("collections", &cols)],
                    ),
            );
        }
        Ok(_) => {}
        Err(e) => tracing::debug!("auto-syncing Steam collections: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn auto_sync_only_imports_new_items_and_respects_user_removals() {
        let mut state = SyncState::default();
        let raw_fav = set(&["620", "70", "999"]);
        let listed_fav = set(&["620", "70"]);
        let raw_cols = BTreeMap::from([("RPG".into(), set(&["620", "999"]))]);
        let listed_cols = BTreeMap::from([("RPG".into(), set(&["620"]))]);

        let (favs, cols) = select_for_import(
            &mut state,
            &raw_fav,
            &listed_fav,
            &raw_cols,
            &listed_cols,
            true,
        );
        assert_eq!(
            favs,
            vec![
                GameId::new(Runner::Steam, "620"),
                GameId::new(Runner::Steam, "70")
            ]
        );
        assert_eq!(cols["RPG"], vec![GameId::new(Runner::Steam, "620")]);
        // Unlisted app 999 was not recorded as seen yet.
        assert!(!state.favourites.contains("999"));

        // Running again produces nothing (if user unfavourited 620 in Irori, it stays unfavourited).
        let (favs2, cols2) = select_for_import(
            &mut state,
            &raw_fav,
            &listed_fav,
            &raw_cols,
            &listed_cols,
            true,
        );
        assert!(favs2.is_empty());
        assert!(cols2.is_empty());

        // When app 999 enters Irori's library, auto-sync picks it up.
        let listed_fav_with_999 = set(&["620", "70", "999"]);
        let listed_cols_with_999 = BTreeMap::from([("RPG".into(), set(&["620", "999"]))]);
        let (favs3, cols3) = select_for_import(
            &mut state,
            &raw_fav,
            &listed_fav_with_999,
            &raw_cols,
            &listed_cols_with_999,
            true,
        );
        assert_eq!(favs3, vec![GameId::new(Runner::Steam, "999")]);
        assert_eq!(cols3["RPG"], vec![GameId::new(Runner::Steam, "999")]);

        // Removing 70 in Steam prunes it from seen; re-adding it in Steam later imports it again.
        let raw_without_70 = set(&["620", "999"]);
        let listed_without_70 = set(&["620", "999"]);
        let (favs4, _) = select_for_import(
            &mut state,
            &raw_without_70,
            &listed_without_70,
            &raw_cols,
            &listed_cols_with_999,
            true,
        );
        assert!(favs4.is_empty());
        assert!(!state.favourites.contains("70"));

        let (favs5, _) = select_for_import(
            &mut state,
            &raw_fav,
            &listed_fav_with_999,
            &raw_cols,
            &listed_cols_with_999,
            true,
        );
        assert_eq!(favs5, vec![GameId::new(Runner::Steam, "70")]);
    }

    #[test]
    fn manual_import_returns_all_listed_items_even_if_previously_seen() {
        let mut state = SyncState {
            favourites: set(&["620"]),
            collections: BTreeMap::from([("RPG".into(), set(&["620"]))]),
            ..Default::default()
        };
        let raw_fav = set(&["620", "70"]);
        let raw_cols = BTreeMap::from([("RPG".into(), set(&["620"]))]);

        let (favs, cols) =
            select_for_import(&mut state, &raw_fav, &raw_fav, &raw_cols, &raw_cols, false);
        assert_eq!(favs.len(), 2);
        assert_eq!(cols["RPG"], vec![GameId::new(Runner::Steam, "620")]);
        assert!(state.favourites.contains("70"));
    }

    #[test]
    fn auto_sync_skips_excluded_collections_and_favourites_but_syncs_new_ones() {
        let mut state = SyncState {
            exclude_favourites: true,
            excluded_collections: BTreeSet::from(["Ignored".to_owned()]),
            ..Default::default()
        };
        let raw_fav = set(&["620"]);
        let raw_cols = BTreeMap::from([
            ("Ignored".into(), set(&["620"])),
            ("Brand New".into(), set(&["70"])),
        ]);

        let (favs, cols) =
            select_for_import(&mut state, &raw_fav, &raw_fav, &raw_cols, &raw_cols, true);
        assert!(favs.is_empty());
        assert!(!cols.contains_key("Ignored"));
        assert_eq!(cols["Brand New"], vec![GameId::new(Runner::Steam, "70")]);
    }
}
