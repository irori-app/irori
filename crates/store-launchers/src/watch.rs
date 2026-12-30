//! Event-driven filesystem watching for third-party launchers.
//!
//! Each configured launcher stores its local library state in a small set of
//! known files and folders (Ubisoft Connect's `configurations` cache and Wine
//! `system.reg`, Battle.net's `product.db`, EA app's game folders and
//! `__Installer/installerdata.xml`, and Rockstar's `system.reg` and
//! `launcher.log`). Watching those directories non-recursively with `notify`
//! and a short settle debounce keeps Irori's library in sync with zero polling
//! and zero recursive watches over game install trees.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use irori_core_io::fs_watch::{self, Event, RecursiveMode, WatchGuard};
use irori_launchers_data::{Launcher, ea, rockstar, taptap, ubisoft};

use crate::{Setup, wine_root};

/// Wait for a launcher to finish writing a burst of files before rescanning.
pub(crate) const SETTLE: Duration = Duration::from_secs(2);

/// Map from watched directory to the set of lower-case entry names that
/// trigger a rescan (`None` means any non-access event directly in that dir).
pub(crate) type WatchMap = BTreeMap<PathBuf, Option<BTreeSet<String>>>;

/// Build the deduplicated directory watch map for the configured launchers.
pub(crate) fn build_watch_map(setups: &BTreeMap<Launcher, Setup>) -> WatchMap {
    let mut map = WatchMap::new();
    if cfg!(windows) {
        let drive = Path::new("C:\\");
        for launcher in Launcher::ALL {
            add_launcher_targets(&mut map, launcher, None, drive);
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let path = PathBuf::from(local)
                .join("Ubisoft Game Launcher/cache/configuration/configurations");
            insert_target(&mut map, &path, false);
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            let path = PathBuf::from(home)
                .join("Documents")
                .join(rockstar::DOCUMENTS_DIR);
            insert_target(&mut map, &path, true);
        }
        if let Some(roaming) = std::env::var_os("APPDATA") {
            let path = PathBuf::from(roaming).join("TapTap").join("taptap.db");
            insert_target(&mut map, &path, false);
        }
        for folder in irori_launchers_data::xbox::gaming_root_folders_windows() {
            insert_target(&mut map, &folder, true);
        }
    } else {
        for (launcher, setup) in setups {
            let root = wine_root(&setup.prefix);
            let drive = irori_launchers_data::drive_c(&root);
            add_launcher_targets(&mut map, *launcher, Some(&root), &drive);
        }
    }
    map
}

fn add_launcher_targets(
    map: &mut WatchMap,
    launcher: Launcher,
    wine_root: Option<&Path>,
    drive: &Path,
) {
    for target in launcher.watch_targets(wine_root, drive) {
        let is_dir = match launcher {
            Launcher::EaApp | Launcher::Rockstar => !target
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("system.reg")),
            Launcher::TapTap => target.ends_with(taptap::GAMES_DIR),
            Launcher::BattleNet | Launcher::Ubisoft => false,
        };
        insert_target(map, &target, is_dir);
    }

    // Before a user folder exists in a fresh Wine prefix, watch `drive_c/users`
    // so the first login or launcher run re-arms watches on the user's folders.
    if matches!(
        launcher,
        Launcher::Ubisoft | Launcher::Rockstar | Launcher::TapTap
    ) && wine_root.is_some()
    {
        let users = drive.join("users");
        if users.is_dir() {
            if matches!(launcher, Launcher::Ubisoft | Launcher::TapTap) {
                let any_user = std::fs::read_dir(&users).ok().is_some_and(|entries| {
                    entries
                        .flatten()
                        .any(|u| u.path().is_dir() && !u.file_name().eq_ignore_ascii_case("Public"))
                });
                if !any_user {
                    insert_target(map, &users, true);
                }
            } else if irori_launchers_data::user_documents(drive).is_empty() {
                insert_target(map, &users, true);
            }
        } else {
            insert_target(map, &users, true);
        }
    }

    // For EA app, watch each existing game folder's `__Installer` dir (or the
    // game folder itself if `__Installer` isn't created yet) non-recursively so
    // writing `installerdata.xml` triggers immediately without watching game
    // asset trees.
    if launcher == Launcher::EaApp {
        for dir in ea::GAME_DIRS {
            let root = drive.join(dir);
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let manifest = path.join(ea::INSTALLER_DATA);
                    insert_target(map, &manifest, false);
                }
            }
        }
    }

    // For Ubisoft, also watch the base `cache/configuration` directory when
    // the file itself does not exist yet so creating `configurations` fires.
    if launcher == Launcher::Ubisoft && wine_root.is_none() {
        insert_target(map, &drive.join(ubisoft::CONFIGURATIONS), false);
    }
}

/// Canonicalize an existing directory on Unix so watched keys match canonical
/// paths reported by kernel backends (for example macOS FSEvents resolving
/// `/var` to `/private/var`, or symlinked Wine prefixes). Windows paths keep
/// their original form to avoid adding a `\\?\` verbatim prefix that does not
/// match `ReadDirectoryChangesW` event paths.
fn normalize_dir(dir: &Path) -> PathBuf {
    #[cfg(unix)]
    {
        std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
    }
    #[cfg(not(unix))]
    {
        dir.to_path_buf()
    }
}

/// Resolve `target` to the nearest existing ancestor directory to watch
/// non-recursively, paired with the child name to match (or `None` when
/// watching an existing directory for any child change).
pub(crate) fn insert_target(map: &mut WatchMap, target: &Path, is_dir: bool) {
    if is_dir && target.is_dir() {
        // Watching all direct children of this directory supersedes name filters.
        map.insert(normalize_dir(target), None);
        return;
    }

    let mut child = target;
    while let Some(parent) = child.parent() {
        if parent.as_os_str().is_empty() {
            break;
        }
        if parent.is_dir() {
            let Some(name) = child.file_name().and_then(|n| n.to_str()) else {
                return;
            };
            let key = name.to_ascii_lowercase();
            match map.entry(normalize_dir(parent)) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(Some(BTreeSet::from([key])));
                }
                std::collections::btree_map::Entry::Occupied(mut o) => {
                    if let Some(names) = o.get_mut() {
                        names.insert(key);
                    }
                }
            }
            return;
        }
        child = parent;
    }
}

/// Returns true when a `notify` event touches one of the watched entries.
pub(crate) fn is_relevant(event: &Event, map: &WatchMap) -> bool {
    if event.kind.is_access() {
        return false;
    }
    event.paths.iter().any(|path| {
        if let Some(parent) = path.parent() {
            let filter = map.get(parent).or_else(|| map.get(&normalize_dir(parent)));
            if let Some(filter) = filter {
                match filter {
                    None => return true,
                    Some(names) => {
                        if path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| names.contains(&n.to_ascii_lowercase()))
                        {
                            return true;
                        }
                    }
                }
            }
        }
        map.contains_key(path) || map.contains_key(&normalize_dir(path))
    })
}

/// Start a non-recursive shared watch for every directory in `map`.
pub(crate) fn start(
    map: &WatchMap,
    tx: tokio::sync::mpsc::UnboundedSender<()>,
) -> notify::Result<WatchGuard> {
    let filter_map = map.clone();
    let mut watcher = fs_watch::subscribe(move |ev| {
        if is_relevant(ev, &filter_map) {
            let _ = tx.send(());
        }
    })?;
    for dir in map.keys() {
        if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
            tracing::warn!("watching {}: {e}", dir.display());
        }
    }
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::EventKind;

    #[test]
    fn resolves_missing_target_to_nearest_existing_ancestor() {
        let tmp = tempfile::tempdir().unwrap();
        let drive = tmp.path().join("drive_c");
        let local = drive.join("users/steamuser/AppData/Local");
        std::fs::create_dir_all(&local).unwrap();

        let target = local.join("Ubisoft Game Launcher/cache/configuration/configurations");
        let mut map = WatchMap::new();
        insert_target(&mut map, &target, false);

        assert_eq!(
            map.get(&normalize_dir(&local)),
            Some(&Some(BTreeSet::from(["ubisoft game launcher".to_string()])))
        );

        // Once the cache directory exists, watching targets `configurations` directly.
        let cfg_dir = target.parent().unwrap();
        std::fs::create_dir_all(cfg_dir).unwrap();
        let mut map = WatchMap::new();
        insert_target(&mut map, &target, false);
        assert_eq!(
            map.get(&normalize_dir(cfg_dir)),
            Some(&Some(BTreeSet::from(["configurations".to_string()])))
        );
    }

    #[cfg(unix)]
    #[test]
    fn matches_canonical_events_for_symlinked_watched_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let real_root = tmp.path().join("real");
        let real_local = real_root.join("AppData/Local");
        std::fs::create_dir_all(&real_local).unwrap();
        let link_root = tmp.path().join("link");
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        let target = link_root
            .join("AppData/Local/Ubisoft Game Launcher/cache/configuration/configurations");
        let mut map = WatchMap::new();
        insert_target(&mut map, &target, false);

        let canonical_child = std::fs::canonicalize(&real_local)
            .unwrap()
            .join("Ubisoft Game Launcher");
        let canonical_event = Event {
            kind: EventKind::Create(notify::event::CreateKind::Folder),
            paths: vec![canonical_child],
            attrs: Default::default(),
        };
        assert!(is_relevant(&canonical_event, &map));
    }

    #[test]
    fn filters_events_by_name_and_ignores_access_events() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("configuration");
        std::fs::create_dir_all(&cfg_dir).unwrap();

        let mut map = WatchMap::new();
        insert_target(&mut map, &cfg_dir.join("configurations"), false);

        let modify_match = Event {
            kind: EventKind::Modify(notify::event::ModifyKind::Any),
            paths: vec![cfg_dir.join("configurations")],
            attrs: Default::default(),
        };
        assert!(is_relevant(&modify_match, &map));

        let access_match = Event {
            kind: EventKind::Access(notify::event::AccessKind::Any),
            paths: vec![cfg_dir.join("configurations")],
            attrs: Default::default(),
        };
        assert!(!is_relevant(&access_match, &map));

        let unrelated = Event {
            kind: EventKind::Modify(notify::event::ModifyKind::Any),
            paths: vec![cfg_dir.join("other.tmp")],
            attrs: Default::default(),
        };
        assert!(!is_relevant(&unrelated, &map));
    }
}
