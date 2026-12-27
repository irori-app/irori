//! One listing per visited directory, shared with the bounded library walk.
//! Never retain directory contents or negative lookups across refreshes.
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::discover::{GameFiles, LIBRARIES, MAX_DEPTH, MAX_ENTRIES, MAX_FILE_BYTES};
use crate::formats;

const AUX_ENTRIES: usize = 8192;
const NAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_DIRECTORIES: usize = 4096;
const MAX_READ_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_TARGETS: usize = 128;

#[derive(Default, Debug, Clone, Copy)]
pub struct IoCounts {
    pub listings: usize,
    pub files: usize,
    pub bytes: usize,
    pub parses: usize,
}

#[derive(Default)]
pub(crate) struct DirLookup {
    listings: HashMap<PathBuf, Vec<(OsString, std::fs::FileType)>>,
    pub configs: HashMap<PathBuf, crate::config::Hint>,
    pub tracked: Vec<(PathBuf, u64)>,
    pub players: HashMap<u32, HashSet<String>>,
    app_ids: HashMap<PathBuf, Option<u32>>,
    walked: usize,
    auxiliary: usize,
    bytes: usize,
    pub truncated: bool,
    pub unavailable: bool,
    pub io: IoCounts,
}

impl DirLookup {
    fn failed(&mut self, error: std::io::Error) {
        if error.kind() != ErrorKind::NotFound {
            self.unavailable = true;
        }
    }

    fn list(&mut self, dir: &Path, install: bool) -> &[(OsString, std::fs::FileType)] {
        if !self.listings.contains_key(dir) {
            if self.listings.len() >= MAX_DIRECTORIES
                || (!install && self.auxiliary >= AUX_ENTRIES)
                || self.bytes >= NAME_BYTES
            {
                self.truncated = true;
                return &[];
            }
            let mut children = Vec::new();
            self.io.listings += 1;
            match std::fs::read_dir(dir) {
                Err(e) => self.failed(e),
                Ok(entries) => {
                    for entry in entries {
                        let (count, limit) = if install {
                            (&mut self.walked, MAX_ENTRIES)
                        } else {
                            (&mut self.auxiliary, AUX_ENTRIES)
                        };
                        if *count >= limit {
                            self.truncated = true;
                            break;
                        }
                        *count += 1;
                        let entry = match entry {
                            Ok(e) => e,
                            Err(e) => {
                                self.failed(e);
                                continue;
                            }
                        };
                        let kind = match entry.file_type() {
                            Ok(t) => t,
                            Err(e) => {
                                self.failed(e);
                                continue;
                            }
                        };
                        let name = entry.file_name();
                        // While walking the installation keep only directories
                        // and file types used by the supported formats.
                        if install
                            && kind.is_file()
                            && !matches!(
                                Path::new(&name).extension().and_then(|s| s.to_str()),
                                Some(ext) if ["ini", "cfg", "txt", "dll", "so", "dylib", "bin", "json"].iter().any(|s| s.eq_ignore_ascii_case(ext))
                            )
                        {
                            continue;
                        }
                        self.bytes += name.len();
                        if self.bytes > NAME_BYTES {
                            self.truncated = true;
                            break;
                        }
                        children.push((name, kind));
                    }
                }
            }
            self.listings.insert(dir.to_owned(), children);
        }
        self.listings
            .get(dir)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn subdirs(&mut self, dir: &Path, links: bool) -> Vec<PathBuf> {
        let mut dirs: Vec<_> = self
            .list(dir, false)
            .iter()
            .filter(|(_, kind)| kind.is_dir() || links && kind.is_symlink())
            .map(|(name, _)| dir.join(name))
            .collect();
        dirs.sort();
        dirs
    }

    /// Resolve existing components and append the unprobed suffix after
    /// the first miss. On Windows the exact lookup already folds case.
    pub fn resolve(&mut self, base: &Path, relative: impl AsRef<Path>) -> PathBuf {
        let mut path = base.to_path_buf();
        let mut parts = relative.as_ref().components();
        while let Some(part) = parts.next() {
            let name = part.as_os_str();
            let exact = path.join(name);
            match exact.try_exists() {
                Ok(true) => {
                    path = exact;
                    continue;
                }
                Err(e) => self.failed(e),
                Ok(false) if !cfg!(windows) => {
                    if let Some((actual, _)) = self
                        .list(&path, false)
                        .iter()
                        .find(|(child, _)| child.eq_ignore_ascii_case(name))
                    {
                        path.push(actual);
                        continue;
                    }
                }
                Ok(false) => {}
            }
            let mut rest = exact;
            if !parts.as_path().as_os_str().is_empty() {
                rest.push(parts.as_path());
            }
            return rest;
        }
        path
    }

    pub fn text(&mut self, path: &Path) -> Result<String, ErrorKind> {
        let remaining = (MAX_READ_BYTES - self.io.bytes) as u64;
        if remaining == 0 {
            self.truncated = true;
            return Err(ErrorKind::OutOfMemory);
        }
        let data = crate::bounded::bytes(path, MAX_FILE_BYTES.min(remaining), "Steam achievement")
            .map_err(|err| {
                let kind = err
                    .downcast_ref::<std::io::Error>()
                    .map_or(ErrorKind::InvalidData, std::io::Error::kind);
                if kind == ErrorKind::InvalidData && remaining < MAX_FILE_BYTES {
                    self.truncated = true;
                }
                if !matches!(kind, ErrorKind::NotFound | ErrorKind::InvalidData) {
                    self.unavailable = true;
                }
                kind
            })?;
        self.io.files += 1;
        self.io.bytes += data.len();
        Ok(formats::decode(&data))
    }

    pub fn fingerprint(text: &str) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        hasher.finish()
    }

    pub fn track(&mut self, path: &Path, text: &str) {
        if self.tracked.len() < MAX_TARGETS {
            self.tracked
                .push((path.to_owned(), Self::fingerprint(text)));
        } else {
            self.truncated = true;
        }
    }

    pub fn id_file(&mut self, dir: &Path, name: &str) -> Option<u32> {
        let path = dir.join(name);
        if let Some(id) = self.app_ids.get(&path) {
            return *id;
        }
        let actual = self.resolve(dir, name);
        let id = self.text(&actual).ok().and_then(|text| {
            let id = formats::app_id(&text)?;
            self.track(&actual, &text);
            Some(id)
        });
        self.app_ids.insert(path, id);
        id
    }

    /// A library may be nested below a different title even if its
    /// immediate parent has no DLL. Stop at the nearest explicit ID.
    pub fn matches_app(&mut self, root: &Path, dir: &Path, app: u32) -> bool {
        for ancestor in dir.ancestors().take(12) {
            if let Some(id) = self
                .id_file(ancestor, "steam_settings/steam_appid.txt")
                .or_else(|| self.id_file(ancestor, "steam_appid.txt"))
            {
                return id == app;
            }
            if ancestor.is_dir() {
                match crate::config::in_dir(self, ancestor) {
                    crate::config::Hint::Known(id) => return id == app,
                    crate::config::Hint::Ambiguous => return false,
                    crate::config::Hint::Missing => {}
                }
            }
            if ancestor == root || !ancestor.starts_with(root) {
                break;
            }
        }
        true
    }

    pub fn dirs(&mut self, game: &GameFiles) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut stack = vec![(game.install_dir.clone(), 0usize)];
        let mut found = Vec::new();
        while let Some((dir, depth)) = stack.pop() {
            let mut marked = false;
            for (name, kind) in self.list(&dir, true) {
                if kind.is_dir() {
                    if name.eq_ignore_ascii_case("steam_settings") {
                        marked = true;
                    } else if depth < MAX_DEPTH {
                        stack.push((dir.join(name), depth + 1));
                    }
                } else if LIBRARIES
                    .iter()
                    .any(|library| name.eq_ignore_ascii_case(library))
                {
                    marked = true;
                }
            }
            if marked {
                found.push(dir);
            }
            if self.truncated {
                break;
            }
        }
        found.sort();
        let mut dirs: Vec<_> = game
            .exe
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .into_iter()
            .chain([game.install_dir.clone()])
            .chain(found)
            .filter(|path| seen.insert(path.clone()))
            .collect();
        if dirs.len() > MAX_TARGETS {
            self.truncated = true;
            dirs.truncate(MAX_TARGETS);
        }
        dirs
    }
}
