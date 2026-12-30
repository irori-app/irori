//! The games a user hid, favourited, or filed into manual collections in
//! Steam, read from the collections the Steam client keeps on this computer.
//!
//! Since Steam's 2019 library, collections (hidden, favourites, and custom
//! collections) live in Steam's cloud and are mirrored in
//! `userdata/<account>/config/cloudstorage/cloud-storage-namespace-1.json`:
//! a list of `[key, entry]` pairs whose `user-collections.*` entries hold
//! each collection as JSON text (`{"id": "...", "name": "...",
//! "added": [ids], "removed": [ids]}`). Changes not yet sent to Steam's
//! cloud wait in `cloud-storage-namespace-1.modified.json`, whose entries win.
//!
//! Steam's Web API has no call that lists them, so a signed-in account sees
//! its Steam collections only when Steam on this computer keeps that
//! account's files. Hidden games stay in the library: Irori hides them with
//! its own mechanism (`GameInfo::store_hidden`), where the user's own choice
//! wins.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_runtime::vdf;
use serde_json::Value;

use crate::account::NOT_GAMES;

/// Steam's offset between a SteamID64 and the account ID that names the
/// user's `userdata` folder.
const STEAMID64_BASE: u64 = 76_561_197_960_265_728;

/// The key of the hidden collection.
const HIDDEN_KEY: &str = "user-collections.hidden";
/// The key of the favourites collection.
const FAVORITE_KEY: &str = "user-collections.favorite";
/// Prefix shared by every Steam collection entry in namespace 1.
const COLLECTION_PREFIX: &str = "user-collections.";

/// Favourites and manual collections read from Steam's local data or client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollections {
    /// True when at least one Steam source (local cloudstorage or client
    /// library) could be read.
    pub known: bool,
    /// Steam app IDs in Steam's Favourites collection.
    pub favourites: BTreeSet<String>,
    /// Manual Steam collections: trimmed display name -> Steam app IDs.
    pub collections: BTreeMap<String, BTreeSet<String>>,
}

/// One manual Steam collection detected in Irori's Steam library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamCollectionPreview {
    pub name: String,
    pub game_count: usize,
}

/// Summary of Steam's favourites and manual collections cached in memory for
/// the Stores > Steam card (no disk I/O on the UI thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsInfo {
    /// True when Steam's local cloudstorage or client library collections were
    /// readable.
    pub known: bool,
    /// Steam favourites currently matching games in Irori's Steam library.
    pub favourites: usize,
    /// Manual Steam collections with at least one game in Irori's Steam library.
    pub collections: usize,
    /// Ordered list of manual Steam collections with matching games in Irori.
    pub collection_items: Vec<SteamCollectionPreview>,
    /// A Steam account is signed in to Irori.
    pub signed_in: bool,
    /// Steam's folder exists on this computer.
    pub steam_found: bool,
}

/// All collections read from one Steam `userdata/<account>` directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LocalCollections {
    pub hidden: HashSet<String>,
    pub favourites: BTreeSet<String>,
    pub collections: BTreeMap<String, BTreeSet<String>>,
}

/// The `userdata` folder of the user whose hidden games count: the signed-in
/// account's (never another user's, whose choices aren't this account's),
/// else the user Steam remembers as the latest on this computer, else the
/// one whose settings were written last.
pub(crate) fn user_dir(steam_dir: &Path, steamid: Option<&str>) -> Option<PathBuf> {
    let userdata = steam_dir.join("userdata");
    if let Some(steamid) = steamid {
        let account = account_id(steamid)?;
        let dir = userdata.join(account.to_string());
        return dir.is_dir().then_some(dir);
    }
    if let Some(dir) = most_recent_user(steam_dir)
        .map(|account| userdata.join(account.to_string()))
        .filter(|d| d.is_dir())
    {
        return Some(dir);
    }
    std::fs::read_dir(&userdata)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .parse::<u64>()
                .is_ok_and(|n| n > 0)
        })
        .filter_map(|e| {
            let modified = std::fs::metadata(e.path().join("config").join("localconfig.vdf"))
                .ok()?
                .modified()
                .ok()?;
            Some((modified, e.path()))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

fn account_id(steamid: &str) -> Option<u64> {
    steamid
        .trim()
        .parse::<u64>()
        .ok()?
        .checked_sub(STEAMID64_BASE)
}

/// The account `config/loginusers.vdf` marks `MostRecent` (or `AutoLogin` on
/// newer Steam clients).
fn most_recent_user(steam_dir: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(steam_dir.join("config").join("loginusers.vdf")).ok()?;
    let doc = vdf::parse(&text);
    doc.get("users")?
        .entries()
        .iter()
        .find_map(|(steamid, user)| {
            let recent = user
                .get("MostRecent")
                .and_then(vdf::Vdf::as_str)
                .is_some_and(|v| v.trim() == "1")
                || user
                    .get("AutoLogin")
                    .and_then(vdf::Vdf::as_str)
                    .is_some_and(|v| v.trim() == "1");
            recent.then(|| account_id(steamid)).flatten()
        })
}

/// Read hidden games, favourites and manual collections of `user_dir` in one
/// pass. `None` when Steam keeps no readable collections there. Blocking.
pub(crate) fn read_collections(user_dir: &Path) -> Option<LocalCollections> {
    let folder = user_dir.join("config").join("cloudstorage");
    let read = |name: &str| {
        let text = std::fs::read_to_string(folder.join(name)).ok()?;
        let entries = parse_namespace(&text);
        if entries.is_none() {
            tracing::debug!("unreadable Steam collections in {}", folder.display());
        }
        entries
    };
    let base = read("cloud-storage-namespace-1.json");
    let modified = read("cloud-storage-namespace-1.modified.json");
    if base.is_none() && modified.is_none() {
        return None;
    }
    let mut entries = base.unwrap_or_default();
    entries.extend(modified.unwrap_or_default());

    let hidden = entries
        .get(HIDDEN_KEY)
        .map(collection_apps)
        .unwrap_or_default();
    let favourites: BTreeSet<String> = entries
        .get(FAVORITE_KEY)
        .map(collection_game_apps)
        .unwrap_or_default();
    let mut collections: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, entry) in &entries {
        if !key.starts_with(COLLECTION_PREFIX) || key == HIDDEN_KEY || key == FAVORITE_KEY {
            continue;
        }
        if let Some((name, apps)) = manual_collection(entry) {
            collections.entry(name).or_default().extend(apps);
        }
    }
    Some(LocalCollections {
        hidden,
        favourites,
        collections,
    })
}

/// The `userdata/<account>/config/cloudstorage` folders relevant to the
/// configured Steam directory (and optional macOS bottle) and signed-in
/// accounts.
pub(crate) fn cloudstorage_dirs(
    steam_dir: &Path,
    bottle_steam_dir: Option<&Path>,
    steamids: &[String],
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push_user = |u: PathBuf| {
        let cs = u.join("config").join("cloudstorage");
        if cs.is_dir() && !out.contains(&cs) {
            out.push(cs);
        }
    };
    for root in std::iter::once(steam_dir).chain(bottle_steam_dir) {
        if steamids.is_empty() {
            if let Some(u) = user_dir(root, None) {
                push_user(u);
            }
        } else {
            for sid in steamids {
                if let Some(u) = user_dir(root, Some(sid)) {
                    push_user(u);
                }
            }
        }
    }
    out
}

/// Read and merge collections across the signed-in Steam accounts (or the
/// most recent local user when none is signed in), including an optional
/// macOS Steam bottle.
pub(crate) fn read_collections_for_accounts(
    steam_dir: &Path,
    bottle_steam_dir: Option<&Path>,
    steamids: &[String],
) -> Option<LocalCollections> {
    let mut combined: Option<LocalCollections> = None;
    let mut merge = |c: LocalCollections| {
        let dst = combined.get_or_insert_with(LocalCollections::default);
        dst.hidden.extend(c.hidden);
        dst.favourites.extend(c.favourites);
        for (name, apps) in c.collections {
            dst.collections.entry(name).or_default().extend(apps);
        }
    };
    for root in std::iter::once(steam_dir).chain(bottle_steam_dir) {
        if steamids.is_empty() {
            if let Some(u) = user_dir(root, None)
                && let Some(c) = read_collections(&u)
            {
                merge(c);
            }
        } else {
            for sid in steamids {
                if let Some(u) = user_dir(root, Some(sid))
                    && let Some(c) = read_collections(&u)
                {
                    merge(c);
                }
            }
        }
    }
    combined
}

/// Merge local cloudstorage collections with Steam Client Library cache.
pub(crate) fn merge_with_client(
    local: Option<&LocalCollections>,
    client: &crate::client_library::ClientCache,
) -> SteamCollections {
    let mut out = SteamCollections {
        known: local.is_some() || (client.collections_known && !client.games.is_empty()),
        ..Default::default()
    };
    if let Some(local) = local {
        out.favourites.extend(local.favourites.iter().cloned());
        for (name, ids) in &local.collections {
            out.collections
                .entry(name.clone())
                .or_default()
                .extend(ids.iter().cloned());
        }
    }
    if client.collections_known {
        out.favourites.extend(client.favourites.iter().cloned());
        for (name, ids) in &client.collections {
            out.collections
                .entry(name.clone())
                .or_default()
                .extend(ids.iter().cloned());
        }
    }
    out
}

impl crate::SteamStore {
    /// Summary of Steam's favourites and manual collections currently in
    /// Irori's Steam library. Reads memory only.
    pub fn collections_info(&self) -> SteamCollectionsInfo {
        let library = self.library.read();
        let favourites = library
            .collections
            .favourites
            .iter()
            .filter(|id| library.by_app.contains_key(*id))
            .count();
        let mut collection_items: Vec<SteamCollectionPreview> = library
            .collections
            .collections
            .iter()
            .filter_map(|(name, ids)| {
                let count = ids
                    .iter()
                    .filter(|id| library.by_app.contains_key(*id))
                    .count();
                (count > 0).then(|| SteamCollectionPreview {
                    name: name.clone(),
                    game_count: count,
                })
            })
            .collect();
        collection_items.sort_by_key(|a| a.name.to_lowercase());
        let collections = collection_items.len();
        SteamCollectionsInfo {
            known: library.collections.known,
            favourites,
            collections,
            collection_items,
            signed_in: self.has_account(),
            steam_found: library.found,
        }
    }

    /// Re-read Steam's local cloudstorage files (and merge any Steam client
    /// library collections) off the calling thread.
    pub async fn collections(&self) -> Result<SteamCollections> {
        let dir = self.steam_dir();
        let bottle_prefix = self
            .active_mac_bottle_config()
            .map(|c| c.expanded_prefix_path());
        let steamids = self.steamids();
        let local = irori_core::task::spawn_blocking(move || {
            let bottle_steam_dir = bottle_prefix
                .as_deref()
                .and_then(crate::bottle::steam_dir_in_bottle);
            read_collections_for_accounts(&dir, bottle_steam_dir.as_deref(), &steamids)
        })
        .await?;
        let client = self.client_games();
        Ok(merge_with_client(local.as_ref(), &client))
    }
}

/// The app IDs the user of `user_dir` hid in Steam. `None` when Steam keeps
/// no readable collections there, so Irori can't tell. Blocking.
#[cfg(test)]
pub(crate) fn hidden_apps(user_dir: &Path) -> Option<HashSet<String>> {
    read_collections(user_dir).map(|c| c.hidden)
}

/// The entries of a namespace file by key; `None` when it isn't one.
pub(crate) fn parse_namespace(text: &str) -> Option<HashMap<String, Value>> {
    let list: Vec<Value> = irori_core_io::json_store::from_str(text).ok()?;
    Some(
        list.into_iter()
            .filter_map(|pair| {
                let mut pair = match pair {
                    Value::Array(pair) if pair.len() == 2 => pair,
                    _ => return None,
                };
                let entry = pair.pop()?;
                let key = pair.pop()?.as_str()?.to_string();
                entry.is_object().then_some((key, entry))
            })
            .collect(),
    )
}

/// The apps of one collection entry: added and not removed again. A deleted
/// entry or one Irori can't read holds none.
pub(crate) fn collection_apps(entry: &Value) -> HashSet<String> {
    let Some(collection) = parse_collection_value(entry) else {
        return HashSet::new();
    };
    extract_app_ids(&collection, false)
}

fn collection_game_apps(entry: &Value) -> BTreeSet<String> {
    let Some(collection) = parse_collection_value(entry) else {
        return BTreeSet::new();
    };
    extract_app_ids(&collection, true).into_iter().collect()
}

/// Parse a manual (non-dynamic) Steam collection into `(trimmed_name, apps)`.
/// Returns `None` for deleted entries, dynamic collections (`filterSpec`),
/// unnamed collections, or collections with no Steam game app IDs.
fn manual_collection(entry: &Value) -> Option<(String, BTreeSet<String>)> {
    let collection = parse_collection_value(entry)?;
    if collection.get("filterSpec").is_some_and(|v| !v.is_null()) {
        return None;
    }
    let name = collection.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let apps: BTreeSet<String> = extract_app_ids(&collection, true).into_iter().collect();
    if apps.is_empty() {
        return None;
    }
    Some((name.to_string(), apps))
}

fn parse_collection_value(entry: &Value) -> Option<Value> {
    if entry.get("is_deleted").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    entry
        .get("value")
        .and_then(Value::as_str)
        .and_then(|text| irori_core_io::json_store::from_str::<Value>(text).ok())
}

fn extract_app_ids(collection: &Value, exclude_not_games: bool) -> HashSet<String> {
    let ids = |field: &str| -> HashSet<String> {
        collection
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .filter(|id| *id > 0 && *id < 1 << 31)
            .filter(|id| !exclude_not_games || !NOT_GAMES.contains(&(*id as u32)))
            .map(|id| id.to_string())
            .collect()
    };
    let removed = ids("removed");
    ids("added")
        .into_iter()
        .filter(|id| !removed.contains(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn namespace(hidden: &str) -> String {
        let value = serde_json::to_string(hidden).unwrap();
        format!(
            r#"[
  ["user-collections.favorite", {{"key": "user-collections.favorite", "timestamp": 1700000000,
     "value": "{{\"id\":\"favorite\",\"added\":[620],\"removed\":[]}}", "version": "12"}}],
  ["{HIDDEN_KEY}", {{"key": "{HIDDEN_KEY}", "timestamp": 1700000001,
     "value": {value}, "version": "13", "conflictResolutionMethod": "custom",
     "strMethodId": "union-collections", "someNewField": [1, 2]}}],
  ["showcases.1", {{"key": "showcases.1", "timestamp": 1, "is_deleted": true, "version": "2"}}],
  "something a newer Steam writes"
]"#
        )
    }

    #[test]
    fn reads_the_hidden_collection() {
        let entries = parse_namespace(&namespace(
            r#"{"id":"hidden","name":"","added":[70,400,620,0,-3,"x"],"removed":[400]}"#,
        ))
        .unwrap();
        let mut ids: Vec<String> = collection_apps(&entries[HIDDEN_KEY]).into_iter().collect();
        ids.sort();
        assert_eq!(ids, ["620", "70"]);
        assert!(collection_apps(&entries["showcases.1"]).is_empty());
        assert!(parse_namespace("{}").is_none());
        assert!(parse_namespace("garbage").is_none());
        // A collection whose text isn't JSON hides nothing.
        let broken = serde_json::json!({"value": "not json"});
        assert!(collection_apps(&broken).is_empty());
    }

    #[test]
    fn local_changes_win_over_the_synced_file() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("userdata/7");
        assert_eq!(hidden_apps(&user), None, "no files: Irori can't tell");
        let folder = user.join("config/cloudstorage");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("cloud-storage-namespace-1.json"),
            namespace(r#"{"id":"hidden","added":[70],"removed":[]}"#),
        )
        .unwrap();
        assert_eq!(hidden_apps(&user), Some(HashSet::from(["70".to_string()])));
        std::fs::write(
            folder.join("cloud-storage-namespace-1.modified.json"),
            namespace(r#"{"id":"hidden","added":[220],"removed":[]}"#),
        )
        .unwrap();
        assert_eq!(hidden_apps(&user), Some(HashSet::from(["220".to_string()])));
        // A user who hid nothing: readable, with no hidden games.
        std::fs::write(folder.join("cloud-storage-namespace-1.json"), "[]").unwrap();
        std::fs::remove_file(folder.join("cloud-storage-namespace-1.modified.json")).unwrap();
        assert_eq!(hidden_apps(&user), Some(HashSet::new()));
    }

    #[test]
    fn picks_the_signed_in_or_latest_user() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path();
        for account in ["5", "7", "0"] {
            std::fs::create_dir_all(steam.join("userdata").join(account).join("config")).unwrap();
        }
        let steamid = |account: u64| (STEAMID64_BASE + account).to_string();
        // The signed-in account's folder, never another user's.
        assert_eq!(
            user_dir(steam, Some(&steamid(7))),
            Some(steam.join("userdata/7"))
        );
        assert_eq!(user_dir(steam, Some(&steamid(9))), None);
        assert_eq!(user_dir(steam, Some("garbage")), None);
        // Without one: the user whose settings were written last…
        std::fs::write(steam.join("userdata/5/config/localconfig.vdf"), "x").unwrap();
        assert_eq!(user_dir(steam, None), Some(steam.join("userdata/5")));
        // …unless Steam marks another as the latest.
        std::fs::create_dir_all(steam.join("config")).unwrap();
        std::fs::write(
            steam.join("config/loginusers.vdf"),
            format!(
                "\"users\" {{ \"{}\" {{ \"MostRecent\" \"0\" }} \"{}\" {{ \"MostRecent\" \"1\" }} }}",
                steamid(5),
                steamid(7)
            ),
        )
        .unwrap();
        assert_eq!(user_dir(steam, None), Some(steam.join("userdata/7")));
        // Newer Steam clients write `AutoLogin` and omit `MostRecent`.
        std::fs::write(
            steam.join("config/loginusers.vdf"),
            format!(
                "\"users\" {{ \"{}\" {{ \"AutoLogin\" \"1\" }} \"{}\" {{ \"AutoLogin\" \"0\" }} }}",
                steamid(5),
                steamid(7)
            ),
        )
        .unwrap();
        assert_eq!(user_dir(steam, None), Some(steam.join("userdata/5")));
        assert_eq!(user_dir(&steam.join("missing"), None), None);
    }

    #[test]
    fn reads_favourites_and_manual_collections_and_skips_dynamic_or_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("userdata/7");
        let folder = user.join("config/cloudstorage");
        std::fs::create_dir_all(&folder).unwrap();

        let fav_val = serde_json::to_string(
            r#"{"id":"favorite","name":"Favorites","added":[620,400,228980,2147483648],"removed":[400]}"#,
        )
        .unwrap();
        let rpg_val = serde_json::to_string(
            r#"{"id":"uc-rpg","name":"  RPGs  ","added":[70,620,220],"removed":[220]}"#,
        )
        .unwrap();
        let dynamic_val = serde_json::to_string(
            r#"{"id":"uc-dyn","name":"Deck Verified","added":[620],"removed":[],"filterSpec":{"nFormatVersion":2}}"#,
        )
        .unwrap();
        let shortcut_only_val = serde_json::to_string(
            r#"{"id":"uc-srm","name":"SNES","added":[3000000000],"removed":[]}"#,
        )
        .unwrap();
        let base = format!(
            r#"[
  ["{FAVORITE_KEY}", {{"key": "{FAVORITE_KEY}", "value": {fav_val}}}],
  ["user-collections.uc-rpg", {{"key": "user-collections.uc-rpg", "value": {rpg_val}}}],
  ["user-collections.uc-dyn", {{"key": "user-collections.uc-dyn", "value": {dynamic_val}}}],
  ["user-collections.uc-srm", {{"key": "user-collections.uc-srm", "value": {shortcut_only_val}}}],
  ["user-collections.uc-del", {{"key": "user-collections.uc-del", "is_deleted": true, "value": {rpg_val}}}]
]"#
        );
        std::fs::write(folder.join("cloud-storage-namespace-1.json"), base).unwrap();

        let parsed = read_collections(&user).unwrap();
        assert_eq!(parsed.favourites, BTreeSet::from(["620".to_string()]));
        assert_eq!(
            parsed.collections,
            BTreeMap::from([(
                "RPGs".to_string(),
                BTreeSet::from(["70".to_string(), "620".to_string()])
            )])
        );

        // `.modified.json` overrides an entry (e.g. removing RPGs and updating favorites).
        let new_fav =
            serde_json::to_string(r#"{"id":"favorite","added":[70,620],"removed":[]}"#).unwrap();
        let modified = format!(
            r#"[
  ["{FAVORITE_KEY}", {{"key": "{FAVORITE_KEY}", "value": {new_fav}}}],
  ["user-collections.uc-rpg", {{"key": "user-collections.uc-rpg", "is_deleted": true}}]
]"#
        );
        std::fs::write(
            folder.join("cloud-storage-namespace-1.modified.json"),
            modified,
        )
        .unwrap();

        let updated = read_collections(&user).unwrap();
        assert_eq!(
            updated.favourites,
            BTreeSet::from(["620".to_string(), "70".to_string()])
        );
        assert!(updated.collections.is_empty());
    }
}
