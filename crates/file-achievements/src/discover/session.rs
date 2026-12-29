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

/// The per-operation read ceiling alone cannot limit the resulting set:
/// each refresh may introduce another large save without touching the rest.
#[derive(Default, Debug)]
struct Retained {
    records: usize,
    id_bytes: usize,
}

impl Retained {
    fn replace(&mut self, old: Option<&Unlocks>, new: &Unlocks) -> bool {
        let bytes = |records: &Unlocks| records.keys().map(String::capacity).sum::<usize>();
        let records = self.records - old.map_or(0, Unlocks::len) + new.len();
        let id_bytes = self.id_bytes - old.map_or(0, bytes) + bytes(new);
        if records > 32_768 || id_bytes > 4 * 1024 * 1024 {
            return false;
        }
        *self = Self { records, id_bytes };
        true
    }
}

#[derive(Debug)]
struct Save {
    file: SaveFile,
    valid: Option<Unlocks>,
    retry: bool,
    pending: Option<(PathBuf, std::time::SystemTime)>,
    user: Option<String>,
    player: Option<String>,
}

#[derive(Debug)]
pub struct Session {
    found: Found,
    saves: Vec<Save>,
    retained: Retained,
    profiles: Vec<Profiles>,
    profile_stamps: Vec<Option<std::time::SystemTime>>,
    targets: Vec<Target>,
    definitions: Vec<PathBuf>,
    language: String,
    users: Option<PathBuf>,
    preferred_user: Option<String>,
    io: IoCounts,
    game: GameFiles,
    host: HostDirs,
    config: Vec<(PathBuf, Option<u64>)>,
    failed_configs: HashSet<PathBuf>,
    preferred_player: Option<String>,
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
    fn update(&mut self, lookup: &mut DirLookup, retained: &mut Retained, initial: bool) {
        self.retry = false;
        self.pending = None;
        match lookup.text(&self.file.path) {
            Ok(text) => {
                lookup.io.parses += 1;
                if let Some(found) = parse(&text, self.file.format) {
                    if retained.replace(self.valid.as_ref(), &found) {
                        self.valid = Some(found);
                    } else {
                        lookup.truncated = true;
                    }
                } else {
                    // During a session, also retry nonempty unparsable first
                    // writes in case a save is still being flushed. On initial
                    // open, leave pre-existing unrelated files out of retries
                    // so they do not suppress the empty baseline.
                    self.retry = !initial || self.valid.is_some() || text.trim().is_empty();
                }
            }
            Err(ErrorKind::NotFound) if self.valid.is_none() => {
                if !cfg!(windows) {
                    self.pending = self.file.path.ancestors().skip(1).take(8).find_map(|path| {
                        path.metadata()
                            .and_then(|m| m.modified())
                            .ok()
                            .map(|t| (path.to_owned(), t))
                    });
                }
            }
            Err(ErrorKind::InvalidData) if self.valid.is_none() => {}
            Err(_) => self.retry = true,
        }
    }
}

impl Session {
    pub fn open(game: &GameFiles, host: &HostDirs, steam_language: &str) -> Option<Self> {
        let mut lookup = DirLookup::default();
        let dirs = lookup.dirs(game);
        let (app_id, source) = resolve_id(&mut lookup, game, &dirs)?;
        let users = game
            .prefix
            .as_ref()
            .map(|prefix| lookup.resolve(prefix, "drive_c/users"));
        let preferred_user = game
            .variables
            .iter()
            .find(|(key, v)| key.eq_ignore_ascii_case("USERNAME") && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_ascii_lowercase());
        let paths = candidates(&mut lookup, game, host, &dirs, app_id);
        let mut session = Self {
            found: Found {
                app_id,
                source: Some(source),
                ..Default::default()
            },
            game: game.clone(),
            host: host.clone(),
            config: Vec::new(),
            failed_configs: HashSet::new(),
            preferred_player: lookup
                .players
                .get(&app_id)
                .filter(|set| set.len() == 1)
                .and_then(|set| set.iter().next().cloned()),
            users,
            preferred_user,
            saves: Vec::new(),
            retained: Retained::default(),
            profile_stamps: paths
                .profiles
                .iter()
                .map(|p| p.root.metadata().and_then(|m| m.modified()).ok())
                .collect(),
            profiles: paths.profiles,
            targets: Vec::new(),
            definitions: Vec::new(),
            language: steam_language.to_owned(),
            io: IoCounts::default(),
        };
        for file in paths.files {
            if file.plausible || file.path.is_file() {
                session.add(&mut lookup, file, true);
            }
        }
        for dir in &dirs {
            let settings = lookup.resolve(dir, "steam_settings");
            if settings.is_dir() && lookup.matches_app(&game.install_dir, dir, app_id) {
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
        let limit = MAX_TARGETS.saturating_sub(
            session.definitions.len() + session.profiles.len() + session.saves.len(),
        );
        session.config = std::mem::take(&mut lookup.tracked)
            .into_iter()
            .map(|(path, fp)| (path, Some(fp)))
            .collect();
        if session.config.len() > limit {
            lookup.truncated = true;
            session.config.truncate(limit);
        }
        session.read_catalogue(&mut lookup);
        session.combine(lookup);
        Some(session)
    }

    fn add(&mut self, lookup: &mut DirLookup, file: SaveFile, initial: bool) {
        if self.saves.len() + self.profiles.len() + self.definitions.len() + self.config.len()
            >= MAX_TARGETS
        {
            lookup.truncated = true;
            return;
        }
        let first_child = |root: &Path| {
            file.path
                .strip_prefix(root)
                .ok()?
                .iter()
                .next()?
                .to_str()
                .map(str::to_ascii_lowercase)
        };
        let user = self
            .users
            .as_deref()
            .and_then(first_child)
            .filter(|s| s != "public");
        let player = self.profiles.iter().find_map(|p| first_child(&p.root));
        let mut save = Save {
            user,
            player,
            file,
            valid: None,
            retry: false,
            pending: None,
        };
        save.update(lookup, &mut self.retained, initial);
        self.saves.push(save);
    }

    fn read_catalogue(&mut self, lookup: &mut DirLookup) {
        for path in &self.definitions {
            if let Ok(text) = lookup.text(path)
                && let Some(parent) = path.parent()
            {
                lookup.io.parses += 1;
                if let Ok(defs) = formats::checked_definitions(&text, &self.language, parent)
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
        self.found.transient_error = !self.failed_configs.is_empty()
            || lookup.unavailable
            || self.saves.iter().any(|s| s.retry && s.valid.is_some());
        self.found.unlocks.clear();
        self.found.emulator_files = !self.found.definitions.is_empty();
        // OS accounts and emulator player names are separate namespaces.
        // Never resolve an ambiguity by enumeration order.
        let mut users = HashSet::new();
        let mut players = HashSet::new();
        for save in self.saves.iter().filter(|s| s.valid.is_some()) {
            users.extend(save.user.as_deref());
            players.extend(save.player.as_deref());
        }
        let sole_user = (users.len() == 1)
            .then(|| users.into_iter().next())
            .flatten();
        let user = self.preferred_user.as_deref().or(sole_user);
        let player = (players.len() == 1)
            .then(|| players.into_iter().next())
            .flatten();
        let player = self.preferred_player.as_deref().or(player);
        self.found.profile = match (user, player) {
            (None, None) => None,
            _ => Some(format!(
                "{}/{}",
                user.unwrap_or_default(),
                player.unwrap_or_default()
            )),
        };
        for save in &self.saves {
            if save.user.as_deref().is_some_and(|s| Some(s) != user)
                || save.player.as_deref().is_some_and(|s| Some(s) != player)
            {
                continue;
            }
            if let Some(unlocks) = &save.valid {
                self.found.emulator_files = true;
                for (name, unlock) in unlocks {
                    formats::merge(&mut self.found.unlocks, name.clone(), *unlock);
                }
            }
        }
        self.found.unlocks = formats::fold(std::mem::take(&mut self.found.unlocks));
        self.rebuild_targets();
    }

    fn rebuild_targets(&mut self) {
        self.targets.clear();
        self.targets.extend(self.saves.iter().map(|save| Target {
            path: save.file.path.clone(),
            kind: TargetKind::File,
        }));
        self.targets.extend(self.profiles.iter().map(|p| Target {
            path: p.root.clone(),
            kind: TargetKind::Directory,
        }));
        self.targets.extend(
            self.definitions
                .iter()
                .chain(self.config.iter().map(|(path, _)| path))
                .map(|path| Target {
                    path: path.clone(),
                    kind: TargetKind::File,
                }),
        );
    }

    /// Release a stale AppID identity once bounded retries for a dirty
    /// configuration file are exhausted, while keeping the config path armed
    /// so recreating it later in the same session can recover.
    pub fn expire_retries(&mut self, paths: &[PathBuf]) -> bool {
        let config_expired = paths.iter().any(|path| {
            self.failed_configs.contains(path) || self.config.iter().any(|(p, _)| p == path)
        });
        if !config_expired {
            return false;
        }
        if let Some(next) = Self::open(&self.game, &self.host, &self.language) {
            *self = next;
            return true;
        }
        self.invalidate_identity();
        true
    }

    fn invalidate_identity(&mut self) {
        self.found = Found::default();
        self.saves.clear();
        self.retained = Retained::default();
        self.profiles.clear();
        self.profile_stamps.clear();
        self.definitions.clear();
        self.failed_configs.clear();
        for (_, fingerprint) in &mut self.config {
            *fingerprint = None;
        }
        self.rebuild_targets();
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
        self.update(paths, true)
    }

    /// Close the registration race without re-listing every ancestor of
    /// pending saves. Real events also resolve changed filename casing.
    pub fn confirm(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        self.update(paths, false)
    }

    fn update(&mut self, paths: &[PathBuf], resolve: bool) -> Vec<PathBuf> {
        let mut lookup = DirLookup::default();
        let dirty: HashSet<_> = paths.iter().collect();
        // A missed event or uncovered target can report an unchanged
        // configuration. Only a changed or missing file justifies re-discovery.
        let mut config_renamed = false;
        let mut renames: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (path, fingerprint) in &mut self.config {
            if !dirty.contains(path) {
                continue;
            }
            if resolve {
                let resolved = resolve_again(&mut lookup, path);
                if resolved != *path {
                    self.failed_configs.remove(path);
                    renames.push((path.clone(), resolved.clone()));
                    *path = resolved;
                    config_renamed = true;
                }
            }
            match lookup.text(path) {
                Ok(text) if Some(DirLookup::fingerprint(&text)) == *fingerprint => {
                    self.failed_configs.remove(path);
                    continue;
                }
                Ok(_) | Err(ErrorKind::NotFound) | Err(ErrorKind::InvalidData) => {
                    if let Some(next) = Self::open(&self.game, &self.host, &self.language)
                        && !next.found.transient_error
                    {
                        *self = next;
                        return self.retry_paths();
                    }
                }
                Err(_) => {}
            }
            self.failed_configs.insert(path.clone());
            self.found.transient_error = true;
            if config_renamed {
                self.rebuild_targets();
            }
            // Reconcile the rest of this batch together after recovering
            // the identity; otherwise a simultaneous save could be lost.
            return paths
                .iter()
                .map(|p| {
                    renames
                        .iter()
                        .find(|(old, _)| old == p)
                        .map_or_else(|| p.clone(), |(_, new)| new.clone())
                })
                .collect();
        }
        for save in &mut self.saves {
            if dirty.contains(&save.file.path) {
                if resolve
                    || save.pending.as_ref().is_some_and(|(parent, stamp)| {
                        parent.metadata().and_then(|m| m.modified()).ok() != Some(*stamp)
                    })
                {
                    save.file.path = resolve_again(&mut lookup, &save.file.path);
                }
                if save.valid.is_none()
                    && save.file.path.is_file()
                    && let Some(parent) = save.file.path.parent()
                    && !lookup.matches_app(parent, parent, self.found.app_id)
                {
                    continue;
                }
                save.update(&mut lookup, &mut self.retained, false);
            }
        }
        let mut additional = Candidates::default();
        for (profile, stamp) in self.profiles.iter_mut().zip(&mut self.profile_stamps) {
            if dirty.contains(&profile.root) {
                let modified = profile.root.metadata().and_then(|m| m.modified()).ok();
                if !resolve && modified.is_some() && *stamp == modified {
                    continue;
                }
                *stamp = modified;
                profile.root = resolve_again(&mut lookup, &profile.root);
                additional.expand(&mut lookup, profile);
            }
        }
        let mut known: HashSet<_> = self.saves.iter().map(|s| s.file.path.clone()).collect();
        for file in additional.files {
            if known.insert(file.path.clone()) {
                self.add(&mut lookup, file, false);
            }
        }
        if self.definitions.iter().any(|path| dirty.contains(path)) {
            for path in &mut self.definitions {
                if resolve {
                    *path = resolve_again(&mut lookup, path);
                }
            }
            self.read_catalogue(&mut lookup);
        }
        self.combine(lookup);
        self.retry_paths()
    }
}
