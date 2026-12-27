//! Per-session parse results. Never keep raw saves or a directory index.
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{
    DirLookup, Found, GameFiles, HostDirs, IoCounts, Unlocks, candidates, formats, parse,
    resolve_id,
};
use crate::locations::{Candidates, Profiles, SaveFile};
use crate::lookup::MAX_TARGETS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetKind {
    File,
    /// Listen for profiles created directly inside this directory.
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    /// Desired final path, including any not-yet-created components.
    pub path: PathBuf,
    pub kind: TargetKind,
}

#[derive(Debug)]
struct Save {
    file: SaveFile,
    valid: Option<Unlocks>,
    retry: bool,
}

#[derive(Debug)]
pub struct Session {
    found: Found,
    saves: Vec<Save>,
    profiles: Vec<Profiles>,
    targets: Vec<Target>,
    definitions: Vec<PathBuf>,
    language: String,
    io: IoCounts,
}

fn resolve_again(lookup: &mut DirLookup, path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_owned();
    }
    for ancestor in path.ancestors().skip(1).take(8) {
        if ancestor.is_dir()
            && let Ok(suffix) = path.strip_prefix(ancestor)
        {
            return lookup.resolve(ancestor, suffix);
        }
    }
    path.to_owned()
}

impl Save {
    fn update(&mut self, lookup: &mut DirLookup) {
        self.retry = false;
        match lookup.text(&self.file.path) {
            Ok(text) => {
                lookup.io.parses += 1;
                if let Some(found) = parse(&text, self.file.format) {
                    self.valid = Some(found);
                } else {
                    // A write may have truncated a previously valid save.
                    self.retry = self.valid.is_some() || text.trim().is_empty();
                }
            }
            Err(ErrorKind::NotFound | ErrorKind::InvalidData) if self.valid.is_none() => {}
            Err(_) => self.retry = true,
        }
    }
}

impl Session {
    pub fn open(game: &GameFiles, host: &HostDirs, steam_language: &str) -> Option<Self> {
        let mut lookup = DirLookup::default();
        let dirs = lookup.dirs(game);
        let (app_id, source) = resolve_id(&mut lookup, game, &dirs)?;
        let paths = candidates(&mut lookup, game, host, &dirs, app_id);
        let mut session = Self {
            found: Found {
                app_id,
                source: Some(source),
                ..Default::default()
            },
            saves: Vec::new(),
            profiles: paths.profiles,
            targets: Vec::new(),
            definitions: Vec::new(),
            language: steam_language.to_owned(),
            io: IoCounts::default(),
        };
        for file in paths.files {
            if file.plausible || file.path.is_file() {
                session.add(&mut lookup, file);
            }
        }
        for dir in &dirs {
            let settings = lookup.resolve(dir, "steam_settings");
            if settings.is_dir() {
                let path = lookup.resolve(&settings, "achievements.json");
                if session.saves.len() + session.profiles.len() + session.definitions.len()
                    >= MAX_TARGETS
                {
                    lookup.truncated = true;
                    break;
                }
                session.definitions.push(path);
            }
        }
        session.read_catalogue(&mut lookup);
        session.combine(lookup);
        Some(session)
    }

    fn add(&mut self, lookup: &mut DirLookup, file: SaveFile) {
        if self.saves.len() + self.profiles.len() + self.definitions.len() >= MAX_TARGETS {
            lookup.truncated = true;
            return;
        }
        let mut save = Save {
            file,
            valid: None,
            retry: false,
        };
        save.update(lookup);
        self.saves.push(save);
    }

    fn read_catalogue(&mut self, lookup: &mut DirLookup) {
        for path in &self.definitions {
            if let Ok(text) = lookup.text(path)
                && let Some(parent) = path.parent()
            {
                lookup.io.parses += 1;
                if let Ok(defs) = formats::goldberg_definitions(&text, &self.language, parent)
                    && !defs.is_empty()
                {
                    self.found.definitions = defs;
                    break;
                }
            }
        }
    }

    fn combine(&mut self, lookup: DirLookup) {
        self.io = lookup.io;
        self.found.truncated |= lookup.truncated;
        self.found.transient_error = lookup.unavailable || self.saves.iter().any(|s| s.retry);
        self.found.unlocks.clear();
        self.found.emulator_files = !self.found.definitions.is_empty();
        self.targets.clear();
        for save in &self.saves {
            self.targets.push(Target {
                path: save.file.path.clone(),
                kind: TargetKind::File,
            });
            if let Some(unlocks) = &save.valid {
                self.found.emulator_files = true;
                for (name, unlock) in unlocks {
                    formats::merge(&mut self.found.unlocks, name.clone(), *unlock);
                }
            }
        }
        self.targets.extend(self.profiles.iter().map(|p| Target {
            path: p.root.clone(),
            kind: TargetKind::Directory,
        }));
        self.targets
            .extend(self.definitions.iter().map(|path| Target {
                path: path.clone(),
                kind: TargetKind::File,
            }));
    }

    /// Relocalize the definitions without rewalking the installation.
    pub fn set_language(&mut self, steam_language: &str) {
        let mut lookup = DirLookup::default();
        if self.language != steam_language {
            self.language = steam_language.to_owned();
            self.read_catalogue(&mut lookup);
        }
        self.io = lookup.io;
    }

    pub fn found(&self) -> &Found {
        &self.found
    }
    pub fn into_found(self) -> Found {
        self.found
    }
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }
    /// Work performed by the latest open or refresh.
    pub fn io_counts(&self) -> IoCounts {
        self.io
    }
    pub fn retry_paths(&self) -> Vec<PathBuf> {
        self.saves
            .iter()
            .filter(|s| s.retry)
            .map(|s| s.file.path.clone())
            .collect()
    }

    /// Refresh only the desired paths reported by the caller. Returns the
    /// affected paths that may have been in the middle of a write.
    pub fn refresh(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut lookup = DirLookup::default();
        let dirty: HashSet<_> = paths.iter().collect();
        for save in &mut self.saves {
            if dirty.contains(&save.file.path) {
                save.file.path = resolve_again(&mut lookup, &save.file.path);
                save.update(&mut lookup);
            }
        }
        let mut additional = Candidates::default();
        for profile in &mut self.profiles {
            if dirty.contains(&profile.root) {
                profile.root = resolve_again(&mut lookup, &profile.root);
                additional.expand(&mut lookup, profile);
            }
        }
        let mut known: HashSet<_> = self.saves.iter().map(|s| s.file.path.clone()).collect();
        for file in additional.files {
            if known.insert(file.path.clone()) {
                self.add(&mut lookup, file);
            }
        }
        if self.definitions.iter().any(|path| dirty.contains(path)) {
            for path in &mut self.definitions {
                *path = resolve_again(&mut lookup, path);
            }
            self.read_catalogue(&mut lookup);
        }
        self.combine(lookup);
        self.retry_paths()
    }
}
