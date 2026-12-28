//! Filtering and directory selection for watching Steam's local library files.

use std::collections::HashSet;
use std::path::PathBuf;

use notify::EventKind;
use notify::event::{AccessKind, AccessMode};

use crate::scan;

/// Classification of a filesystem event inside Steam's watched folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchChange {
    /// A `.acf` app manifest changed: rescan installed games.
    Manifest,
    /// A `.vdf` library list (`libraryfolders.vdf`) or a Steam root folder
    /// child (`steamapps` / `config`) changed: re-arm watched directories and
    /// rescan installed games.
    LibraryList,
}

/// Classify a `notify::Event` to decide whether Steam's library should be
/// rescanned and whether watched directories need re-arming.
///
/// Accepts `Create`, `Modify`, `Remove`, and `Access(Close(Write))` (Linux
/// `IN_CLOSE_WRITE`), while rejecting read/open/non-write access events.
pub(crate) fn classify_watch_event(event: &notify::Event) -> Option<WatchChange> {
    let is_write = matches!(
        event.kind,
        EventKind::Create(_)
            | EventKind::Modify(_)
            | EventKind::Remove(_)
            | EventKind::Access(AccessKind::Close(AccessMode::Write))
    );
    if !is_write {
        return None;
    }

    let mut matched_manifest = false;
    for path in &event.paths {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("vdf") {
                return Some(WatchChange::LibraryList);
            }
            if ext.eq_ignore_ascii_case("acf") {
                matched_manifest = true;
            }
            if ext.eq_ignore_ascii_case("json")
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name.eq_ignore_ascii_case("cloud-storage-namespace-1.json")
                    || name.eq_ignore_ascii_case("cloud-storage-namespace-1.modified.json"))
            {
                matched_manifest = true;
            }
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && (name.eq_ignore_ascii_case("steamapps") || name.eq_ignore_ascii_case("config"))
        {
            return Some(WatchChange::LibraryList);
        }
    }
    matched_manifest.then_some(WatchChange::Manifest)
}

/// Whether `event` can affect the set of locally installed Steam games or
/// Steam's library folder configuration.
#[cfg(test)]
pub(crate) fn is_relevant_watch_event(event: &notify::Event) -> bool {
    classify_watch_event(event).is_some()
}

/// Directories to watch non-recursively for `installs`:
/// - `<library>/steamapps` for every known Steam library,
/// - `<steam_dir>/config` (for `config/libraryfolders.vdf`),
/// - `<steam_dir>` itself while `steamapps` or `config` does not exist yet so
///   the first Steam install is caught and re-armed automatically.
pub(crate) fn watch_folders(installs: &[PathBuf]) -> Vec<PathBuf> {
    let mut raw = Vec::new();
    for library in scan::libraries(installs) {
        raw.push(library.join("steamapps"));
    }
    for steam_dir in installs {
        let config = steam_dir.join("config");
        let steamapps = steam_dir.join("steamapps");
        if config.is_dir() {
            raw.push(config);
        }
        if steam_dir.is_dir() && (!steamapps.is_dir() || !steam_dir.join("config").is_dir()) {
            raw.push(steam_dir.clone());
        }
    }
    let mut seen = HashSet::new();
    let mut folders: Vec<PathBuf> = raw
        .into_iter()
        .filter(|p| p.is_dir())
        .filter(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .collect();
    folders.sort();
    folders
}

impl super::SteamStore {
    /// Watch the `steamapps` and `config` folders of every Steam library and
    /// read the library again once they settle, so installs and removals made
    /// in Steam show without a manual refresh. Re-armed when the libraries change.
    pub(crate) fn watch_libraries(&self) {
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        use irori_core::{Event, Runner};
        use irori_core_io::fs_watch::{self, RecursiveMode};

        if !self.scans_local() {
            *self.watcher.lock() = None;
            return;
        }
        let mut folders = watch_folders(&self.steam_installs());
        let mut seen: HashSet<PathBuf> = folders
            .iter()
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
            .collect();
        for lib in self.extra_watch_libraries() {
            let sa = lib.join("steamapps");
            if sa.is_dir() && seen.insert(std::fs::canonicalize(&sa).unwrap_or_else(|_| sa.clone()))
            {
                folders.push(sa);
            }
        }
        let bottle_steam_dir = self
            .active_mac_bottle_config()
            .and_then(|cfg| crate::bottle::steam_dir_in_bottle(&cfg.expanded_prefix_path()));
        if let Some(cfg) = self.active_mac_bottle_config() {
            for lib in crate::bottle::bottle_libraries(&cfg.expanded_prefix_path()) {
                let sa = crate::bottle::resolve_case_insensitive(&lib, &["steamapps"]);
                if sa.is_dir() && !folders.contains(&sa) {
                    folders.push(sa);
                }
            }
        }
        for cs in crate::hidden::cloudstorage_dirs(
            &self.steam_dir(),
            bottle_steam_dir.as_deref(),
            &self.steamids(),
        ) {
            if !folders.contains(&cs) {
                folders.push(cs);
            }
        }
        folders.sort();
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(f, _)| *f == folders) {
            return;
        }
        *slot = None;
        if folders.is_empty() {
            return;
        }
        let runtime = {
            let mut rt = self.runtime.lock();
            if rt.is_none() {
                *rt = tokio::runtime::Handle::try_current().ok();
            }
            rt.clone()
        };
        let Some(runtime) = runtime else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<WatchChange>();
        let watcher = fs_watch::subscribe(move |event| {
            if let Some(change) = classify_watch_event(event) {
                let _ = tx.send(change);
            }
        });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("watching Steam libraries: {e}");
                return;
            }
        };
        let mut actually_watched = Vec::with_capacity(folders.len());
        for folder in folders {
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => actually_watched.push(folder),
                Err(e) => tracing::warn!("watching {}: {e}", folder.display()),
            }
        }
        if actually_watched.is_empty() {
            return;
        }
        let me = self.me.clone();
        runtime.spawn(async move {
            while let Some(mut change) = rx.recv().await {
                loop {
                    let settle = me.upgrade().map_or(super::SETTLE, |s| {
                        Duration::from_millis(s.watch_settle_ms.load(Ordering::Relaxed))
                    });
                    match tokio::time::timeout(settle, rx.recv()).await {
                        Ok(Some(next)) => {
                            if next == WatchChange::LibraryList {
                                change = WatchChange::LibraryList;
                            }
                        }
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                let Some(store) = me.upgrade() else { return };
                if !store.scans_local() {
                    return;
                }
                if change == WatchChange::LibraryList {
                    store.watch_libraries();
                }
                let found = store.library.read().found;
                match store.scan().await {
                    Ok(changed) => {
                        if store.library.read().found != found {
                            store.bus.emit(Event::AccountChanged(Runner::Steam));
                        }
                        if changed {
                            store.bus.emit(Event::LibraryChanged(Runner::Steam));
                        }
                    }
                    Err(e) => tracing::warn!("reading the Steam library again: {e:#}"),
                }
            }
        });
        *slot = Some((actually_watched, watcher));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange, ModifyKind, RemoveKind, RenameMode};

    fn ev(kind: EventKind, paths: &[&str]) -> notify::Event {
        let mut event = notify::Event::new(kind);
        for p in paths {
            event = event.add_path(PathBuf::from(p));
        }
        event
    }

    #[test]
    fn relevant_event_filter_accepts_writes_and_close_write_and_rejects_reads() {
        let acf = "/steam/steamapps/appmanifest_400.acf";
        let upper_acf = "/steam/steamapps/APPMANIFEST_400.ACF";
        let vdf = "/steam/config/libraryfolders.vdf";
        let upper_vdf = "/steam/config/LIBRARYFOLDERS.VDF";
        let txt = "/steam/steamapps/notes.txt";

        assert_eq!(
            classify_watch_event(&ev(EventKind::Create(CreateKind::File), &[acf])),
            Some(WatchChange::Manifest)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Modify(ModifyKind::Data(DataChange::Content)),
                &[acf]
            )),
            Some(WatchChange::Manifest)
        );
        assert_eq!(
            classify_watch_event(&ev(EventKind::Remove(RemoveKind::File), &[acf])),
            Some(WatchChange::Manifest)
        );
        // Linux inotify IN_CLOSE_WRITE maps to Access(Close(Write)).
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                &[acf]
            )),
            Some(WatchChange::Manifest)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                &[upper_acf]
            )),
            Some(WatchChange::Manifest)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                &[vdf]
            )),
            Some(WatchChange::LibraryList)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["/steam/config/tmp.tmp", upper_vdf]
            )),
            Some(WatchChange::LibraryList)
        );

        // Non-write access events are rejected.
        for rejected_kind in [
            EventKind::Access(AccessKind::Open(AccessMode::Any)),
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
            EventKind::Access(AccessKind::Close(AccessMode::Any)),
            EventKind::Access(AccessKind::Any),
            EventKind::Other,
        ] {
            assert!(
                !is_relevant_watch_event(&ev(rejected_kind, &[acf])),
                "expected {rejected_kind:?} on .acf to be ignored"
            );
            assert!(
                !is_relevant_watch_event(&ev(rejected_kind, &[vdf])),
                "expected {rejected_kind:?} on .vdf to be ignored"
            );
        }

        // Unrelated file extensions are rejected even on write events.
        assert!(!is_relevant_watch_event(&ev(
            EventKind::Create(CreateKind::File),
            &[txt]
        )));
        assert!(!is_relevant_watch_event(&ev(
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            &["/steam/steamapps/downloading/400/data.bin"]
        )));
        assert!(!is_relevant_watch_event(&ev(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/steam/userdata/7/config/cloudstorage/other.json"]
        )));

        // Steam cloudstorage namespace writes trigger a rescan for collections/hidden.
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                &["/steam/userdata/7/config/cloudstorage/cloud-storage-namespace-1.json"]
            )),
            Some(WatchChange::Manifest)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Modify(ModifyKind::Data(DataChange::Content)),
                &["/steam/userdata/7/config/cloudstorage/cloud-storage-namespace-1.modified.json"]
            )),
            Some(WatchChange::Manifest)
        );
        assert!(!is_relevant_watch_event(&ev(
            EventKind::Access(AccessKind::Read),
            &["/steam/userdata/7/config/cloudstorage/cloud-storage-namespace-1.json"]
        )));

        // Creating steamapps/ or config/ under a watched Steam root triggers re-arm.
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Create(CreateKind::Folder),
                &["/steam/steamapps"]
            )),
            Some(WatchChange::LibraryList)
        );
        assert_eq!(
            classify_watch_event(&ev(
                EventKind::Create(CreateKind::Folder),
                &["/steam/config"]
            )),
            Some(WatchChange::LibraryList)
        );
    }

    #[test]
    fn watch_folders_includes_config_steamapps_and_root_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(&steam).unwrap();

        // Before steamapps/ or config/ exist, watch the Steam root directory.
        assert_eq!(
            watch_folders(std::slice::from_ref(&steam)),
            vec![steam.clone()]
        );

        // Once both steamapps/ and config/ exist, watch both and stop watching root.
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(steam.join("config")).unwrap();
        let mut expected = vec![steam.join("config"), steam.join("steamapps")];
        expected.sort();
        assert_eq!(watch_folders(std::slice::from_ref(&steam)), expected);

        // Adding a second library in config/libraryfolders.vdf adds its steamapps/.
        let second = dir.path().join("SecondLib");
        std::fs::create_dir_all(second.join("steamapps")).unwrap();
        let escaped = |p: &std::path::Path| p.to_string_lossy().replace('\\', "\\\\");
        std::fs::write(
            steam.join("config/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                escaped(&steam),
                escaped(&second)
            ),
        )
        .unwrap();
        let mut expected = vec![
            steam.join("config"),
            steam.join("steamapps"),
            second.join("steamapps"),
        ];
        expected.sort();
        assert_eq!(watch_folders(std::slice::from_ref(&steam)), expected);
    }
}
