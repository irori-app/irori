//! The ROM library ([`Runner::Emulation`]): console and retro games in the
//! folders the user chose (`iroriRomFolders`), played with emulators from
//! `irori-engines`.
//!
//! The store's optional account is a RetroAchievements one ([`retro`]),
//! which adds the games' achievements. Covers are LaunchBox's box of the
//! game's region where its games database has the game ([`launchbox`]),
//! else libretro's thumbnail. The library is `<store config>/library.json`;
//! [`irori_core::Store<irori_settings_schema::GameSettings>::refresh`] rescans the folders (incrementally: unchanged files are
//! not looked at again) and a file watcher rescans after changes while Irori
//! runs. Removing a game from the library never deletes its files; it is
//! remembered so a rescan doesn't bring it back.
//!
//! Launching picks the game's emulator (its own choice, else the system's
//! default, else the first recommended one installed), installs a missing
//! RetroArch core on the way, checks the system's BIOS files and hands back
//! the emulator's command for the services layer to run like any game.

mod cover;
mod covers;
pub mod exo;
mod flatpak_hud;
mod game_info;
pub mod launchbox;
mod library_file;
mod names;
pub mod retro;
pub mod romm;
mod scan;
pub mod scummvm;
mod store_impl;

pub use cover::{CoverSlot, cover_slot_for_dimensions};
use cover::{ranked, thumbnail_url};
#[cfg(test)]
use flatpak_hud::apply_hud_to_flatpak_launch;
use game_info::game_info;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, EventBus, GameInfo, Paths, Runner};
use irori_core_io::json_store;
use irori_engines::{EngineRef, systems};
use irori_settings_schema::SettingsFn;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

pub use irori_romm_api::RommError;
pub use launchbox::LaunchBoxStatus;
pub use names::{RomName, parse as parse_name};
pub use romm::save_sync::RommPendingSyncReport;
pub use romm::{
    ROMM_APP_PREFIX, RommConnectInput, RommExcludedGame, RommMeta, RommPlatformConfig,
    RommStatusSnapshot, RommSyncReport, is_romm_app_name,
};
pub use scan::{FolderScanSummary, RomEntry, UnrecognizedReason, dos_program};
pub use scummvm::{ScummvmMeta, ScummvmUpsertItem, ScummvmUpsertReport};

/// How long the watcher waits for a burst of changes to settle.
const SETTLE: Duration = Duration::from_secs(2);

/// LaunchBox games a search lists at most.
const LAUNCHBOX_RESULTS: usize = 30;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LibraryFile {
    pub(crate) entries: Vec<RomEntry>,
    /// Games added one by one (Add game, Lutris import), kept across scans.
    pub(crate) added: Vec<RomEntry>,
    /// Files and folders the user removed from the library.
    pub(crate) removed: BTreeSet<PathBuf>,
    /// Last per-folder scan diagnostics (roots plus subfolders with
    /// unrecognized files or active overrides).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) folders: Vec<FolderScanSummary>,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) entries: Vec<RomEntry>,
    pub(crate) added: Vec<RomEntry>,
    pub(crate) removed: BTreeSet<PathBuf>,
    pub(crate) folders: Vec<FolderScanSummary>,
    pub(crate) games: Vec<Arc<GameInfo>>,
}

/// Callback returning the per-game pinned LaunchBox ID (`iroriLaunchBoxId`)
/// for a ROM `app_name`, or `None` when unpinned.
pub type LaunchBoxPinFn = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The ROM library store.
pub struct EmulationStore {
    me: Weak<EmulationStore>,
    bus: EventBus,
    settings: SettingsFn,
    library_file: PathBuf,
    cache_file: PathBuf,
    playlists: PathBuf,
    exo_launch: PathBuf,
    state: RwLock<State>,
    /// One scan at a time.
    scan_lock: tokio::sync::Mutex<()>,
    scanning: AtomicBool,
    watcher: Mutex<Option<(Vec<PathBuf>, irori_core_io::fs_watch::WatchGuard)>>,
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    retro: retro::Retro,
    launchbox: launchbox::Covers,
    libretro_cache: PathBuf,
    libretro_endpoints: Mutex<Option<irori_extras::libretro_thumbs::probe::ProbeEndpoints>>,
    probed_media: RwLock<HashMap<String, irori_extras::libretro_thumbs::probe::ProbedMedia>>,
    pub(crate) romm: romm::RommState,
    pub(crate) save_roots_override: RwLock<Option<irori_engines::cheevos::Roots>>,
}

impl EmulationStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_parts(
            bus,
            settings,
            paths.store_config_dir(&Runner::Emulation),
            paths.store_cache_dir(&Runner::Emulation),
            Some(irori_extras::launchbox::METADATA_URL.into()),
        )
    }

    /// A store keeping its files in the given folders (tests). It never
    /// downloads LaunchBox's database.
    pub fn with_dirs(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
    ) -> Arc<Self> {
        Self::with_parts(bus, settings, config_dir, cache_dir, None)
    }

    /// A store downloading LaunchBox's database from `launchbox_url`, when
    /// given (the app's store, or a test's own server).
    pub fn with_parts(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
        launchbox_url: Option<String>,
    ) -> Arc<Self> {
        let retro = retro::Retro::new(&config_dir, &cache_dir, Default::default());
        let online = launchbox_url.is_some();
        let launchbox = launchbox::Covers::new(cache_dir.join("launchbox"), launchbox_url);
        let romm = romm::RommState::new(&config_dir, &cache_dir);
        let libretro_endpoints =
            online.then(irori_extras::libretro_thumbs::probe::ProbeEndpoints::default);
        Arc::new_cyclic(|me| Self {
            retro,
            launchbox,
            libretro_cache: cache_dir.join("libretro-media"),
            libretro_endpoints: Mutex::new(libretro_endpoints),
            probed_media: RwLock::new(HashMap::new()),
            romm,
            save_roots_override: RwLock::new(None),
            me: me.clone(),
            bus,
            settings,
            library_file: config_dir.join("library.json"),
            cache_file: cache_dir.join("scan-cache.json"),
            playlists: cache_dir.join("playlists"),
            exo_launch: cache_dir.join("exo-launch"),
            state: RwLock::new(State::default()),
            scan_lock: tokio::sync::Mutex::new(()),
            scanning: AtomicBool::new(false),
            watcher: Mutex::new(None),
            runtime: Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub(crate) fn set_libretro_endpoints(
        &self,
        ep: irori_extras::libretro_thumbs::probe::ProbeEndpoints,
    ) {
        *self.libretro_endpoints.lock() = Some(ep);
    }

    /// Register a callback returning each ROM's pinned `iroriLaunchBoxId` so
    /// LaunchBox Layer 1 art and Layer 2 details honor per-game pins.
    pub fn set_launchbox_pin_lookup(&self, lookup: LaunchBoxPinFn) {
        self.launchbox.set_pin_lookup(lookup);
    }

    #[cfg(test)]
    pub(crate) fn set_save_roots(&self, r: irori_engines::cheevos::Roots) {
        *self.save_roots_override.write() = Some(r);
    }
    fn build_game_info(&self, entry: &RomEntry) -> Arc<GameInfo> {
        let probed = self.probed_media.read().get(&entry.app_name).cloned();
        Arc::new(self.launchbox.game_info(entry, probed.as_ref()))
    }

    /// Whether a scan is running.
    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed)
    }

    /// Per-folder summary from the most recent scan (in-memory; never blocks).
    pub fn scan_report(&self) -> Vec<FolderScanSummary> {
        self.state.read().folders.clone()
    }

    /// Preview the ROMs and console games in `folder` without adding the
    /// folder to the library. Also resolves LaunchBox covers when its index
    /// is already downloaded. Blocking; call off the UI thread.
    pub fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry> {
        self.scan_folder_preview_report(folder).0
    }

    /// Preview the ROMs in `folder` along with the count of game-like files
    /// (such as ambiguous `.bin`/`.cue`/`.iso`/`.chd`/`.rvz` disc images)
    /// that could not be matched to a console without a console-named folder.
    pub fn scan_folder_preview_report(&self, folder: &Path) -> (Vec<RomEntry>, usize) {
        self.scan_folder_preview_report_for_system(folder, None)
    }

    /// A console chosen by the caller only affects this preview, never saved mappings.
    pub fn preview_for_system(
        &self,
        folder: &Path,
        system: Option<&str>,
    ) -> (Vec<RomEntry>, usize) {
        let mut overrides = self.folder_overrides();
        if let Some(id) = system.filter(|id| systems::get(id).is_some()) {
            overrides
                .entry(folder.to_path_buf())
                .or_insert_with(|| id.to_owned());
        }
        let scanned = scan::scan(
            &[folder.to_path_buf()],
            &overrides,
            &scan::ScanCache::default(),
            &self.playlists,
            &|_| {},
        );
        self.launchbox.match_entries(&scanned.entries);
        (scanned.entries, scanned.unrecognized)
    }

    /// Preview the ROMs in `folder`, optionally forcing `folder` to be treated
    /// as `system_override` (used when the user picks a console inline inside
    /// `Add games from a folder`).
    pub fn scan_folder_preview_report_for_system(
        &self,
        folder: &Path,
        system_override: Option<&str>,
    ) -> (Vec<RomEntry>, usize) {
        let mut overrides = self.folder_overrides();
        if let Some(sys) = system_override.map(str::trim).filter(|s| !s.is_empty()) {
            overrides.insert(folder.to_path_buf(), sys.to_owned());
        }
        let scanned = scan::scan(
            &[folder.to_path_buf()],
            &overrides,
            &scan::ScanCache::default(),
            &self.playlists,
            &|_| {},
        );
        self.launchbox.match_entries(&scanned.entries);
        (scanned.entries, scanned.unrecognized)
    }

    /// Preview an explicit list of dropped files as emulated ROM entries,
    /// optionally forcing every file to `system_override`. Returns recognized
    /// entries alongside the count of unrecognized game-like files.
    pub fn scan_files_preview_report_for_system(
        &self,
        files: &[PathBuf],
        system_override: Option<&str>,
    ) -> (Vec<RomEntry>, usize) {
        let overrides = self.folder_overrides();
        let (entries, unrecognized) = scan::preview::preview_files_for_system(
            files,
            &overrides,
            &self.playlists,
            system_override,
        );
        self.launchbox.match_entries(&entries);
        (entries, unrecognized)
    }

    /// Preview the box-art URL Irori shows for `entry` (eXo local art,
    /// LaunchBox box art when matched, else libretro thumbnail).
    pub fn preview_cover(&self, entry: &RomEntry) -> Option<String> {
        let local = entry
            .exo
            .as_ref()
            .and_then(|x| x.local_cover.as_deref())
            .map(exo::media::path_to_file_url)
            .or_else(|| entry.romm.as_ref().and_then(romm::local_cover_url));
        local.or_else(|| self.launchbox.cover(entry)).or_else(|| {
            systems::get(&entry.system)
                .filter(|s| !s.libretro.is_empty())
                .and_then(|s| thumbnail_url(&s.libretro, entry.stem.trim()))
        })
    }

    /// The library entry of `app_name`.
    pub fn entry(&self, app_name: &str) -> Option<RomEntry> {
        if romm::is_romm_app_name(app_name) {
            return (self.settings)()
                .romm
                .then(|| self.romm.entry(app_name))
                .flatten();
        }
        let s = self.state.read();
        s.entries
            .iter()
            .chain(&s.added)
            .find(|e| e.app_name == app_name)
            .cloned()
    }

    /// Add one game outside the ROM folders: a ROM, disc image or program,
    /// or a DOS or ScummVM game folder. `system` is detected from the file
    /// when not given. Adding a game that is already there returns its id.
    pub async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<irori_core::GameId> {
        let meta = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("{} was not found", path.display()))?;
        let system = match system {
            Some(id) => {
                systems::get(id).with_context(|| format!("Irori does not know the system {id}"))?
            }
            None if meta.is_dir() => bail!("Choose the system of the game in {}", path.display()),
            None => {
                let p = path.to_path_buf();
                irori_core::task::spawn_blocking(move || systems::detect(&p, None))
                    .await
                    .context("detecting the system stopped")?
                    .with_context(|| {
                        format!("Irori can’t tell which system {} is for", path.display())
                    })?
            }
        };
        let main = if meta.is_dir() && system.id == "dos" {
            let dir = path.to_path_buf();
            irori_core::task::spawn_blocking(move || scan::dos_program(&dir))
                .await
                .context("looking for the program stopped")?
                .with_context(|| format!("{} holds no DOS program", path.display()))?
        } else if meta.is_dir() && !system.folder_main.is_empty() {
            // The program engines open (`PS3_GAME/USRDIR/EBOOT.BIN`).
            system
                .folder_main
                .iter()
                .map(|rel| path.join(rel))
                .find(|p| p.is_file())
                .with_context(|| format!("{} holds no {} game", path.display(), system.name))?
        } else {
            path.to_path_buf()
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = names::parse(&stem);
        // The title the game gives itself, as the scanner reads it.
        let own_title = {
            let (p, is_dir) = (path.to_path_buf(), meta.is_dir());
            irori_core::task::spawn_blocking(move || {
                if is_dir {
                    systems::folder_title(system, &p)
                } else if system.takes_disc_image(&p) {
                    systems::image_title(system, &p)
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten()
        };
        let entry = RomEntry {
            app_name: scan::app_name_of(&system.id, path),
            system: system.id.clone(),
            title: title
                .filter(|t| !t.trim().is_empty())
                .or(own_title)
                .unwrap_or(name.title),
            tags: name.tags,
            path: main,
            discs: Vec::new(),
            size: if meta.is_file() { meta.len() } else { 0 },
            stem,
            root: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            exo: None,
            romm: None,
            scummvm: None,
        };
        let id = irori_core::GameId::new(Runner::Emulation, entry.app_name.as_str());
        self.mutate_state(|s| {
            s.removed.remove(&entry.path);
            if !s
                .entries
                .iter()
                .chain(&s.added)
                .any(|e| e.app_name == entry.app_name)
            {
                s.added.push(entry);
            }
        });
        self.save().await?;
        self.update_covers().await;
        self.launchbox_when_due();
        Ok(id)
    }

    /// Add multiple already-scanned ROM entries in one atomic state mutation,
    /// disk save, and cover refresh (used by `Scan folder` for large ROM folders).
    pub async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<irori_core::GameId>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::with_capacity(entries.len());
        let mut changed = false;
        self.mutate_state(|s| {
            for entry in entries {
                let id = irori_core::GameId::new(Runner::Emulation, entry.app_name.as_str());
                ids.push(id);
                if s.removed.remove(&entry.path) {
                    changed = true;
                }
                if !s
                    .entries
                    .iter()
                    .chain(&s.added)
                    .any(|e| e.app_name == entry.app_name)
                {
                    s.added.push(entry);
                    changed = true;
                }
            }
        });
        if changed {
            self.save().await?;
            self.update_covers().await;
            self.launchbox_when_due();
        }
        Ok(ids)
    }

    /// Add or update a single ScummVM game with an explicit target or game id
    /// (for example from Lutris import).
    pub async fn add_scummvm_game(
        &self,
        path: &Path,
        title: Option<String>,
        meta: ScummvmMeta,
    ) -> Result<irori_core::GameId> {
        let stem = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parsed = scummvm::parse_name(&stem);
        let item = ScummvmUpsertItem {
            title: title
                .filter(|t| !t.trim().is_empty())
                .unwrap_or(parsed.title),
            tags: parsed.tags,
            stem,
            path: path.to_path_buf(),
            meta,
        };
        let report = self.upsert_scummvm_entries(vec![item]).await?;
        report
            .ids
            .into_iter()
            .next()
            .context("ScummVM target cannot be empty")
    }

    /// Add new ScummVM target entries and update existing targets' paths and
    /// metadata in place without duplicating games.
    pub async fn upsert_scummvm_entries(
        &self,
        items: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport> {
        let mut report = ScummvmUpsertReport::default();
        self.mutate_state(|s| {
            report = scummvm::apply_upserts(&mut s.added, &mut s.removed, items);
        });
        if report.imported > 0 || report.updated > 0 {
            self.save().await?;
            self.update_covers().await;
            self.launchbox_when_due();
        }
        Ok(report)
    }

    /// Currently stored ScummVM target names mapped to their configured data
    /// folders (in-memory read, never blocks).
    pub fn scummvm_targets(&self) -> HashMap<String, PathBuf> {
        self.state
            .read()
            .added
            .iter()
            .filter_map(|e| {
                e.scummvm
                    .as_ref()
                    .map(|m| (m.target.clone(), e.path.clone()))
            })
            .collect()
    }

    fn folders(&self) -> Vec<PathBuf> {
        (self.settings)()
            .rom_folders
            .iter()
            .filter(|f| !f.trim().is_empty())
            .map(|f| irori_core::paths::expand_home(f))
            .collect()
    }

    fn folder_overrides(&self) -> HashMap<PathBuf, String> {
        (self.settings)()
            .rom_folder_systems
            .iter()
            .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
            .map(|(k, v)| (irori_core::paths::expand_home(k), v.trim().to_string()))
            .collect()
    }

    #[cfg(test)]
    fn publish(&self, entries: Vec<RomEntry>, added: Vec<RomEntry>, removed: BTreeSet<PathBuf>) {
        let folders = self.state.read().folders.clone();
        self.publish_file(
            LibraryFile {
                entries,
                added,
                removed,
                folders,
            },
            false,
        );
    }

    /// Mutate the in-memory ROM state in place, rebuild the published
    /// [`GameInfo`] snapshot without cloning stored entry lists, and notify
    /// subscribers.
    fn mutate_state(&self, edit: impl FnOnce(&mut State)) {
        let romm_entries = if (self.settings)().romm {
            self.romm.visible_entries()
        } else {
            Vec::new()
        };
        {
            let mut state = self.state.write();
            edit(&mut state);
            library_file::rebuild_games(&mut state, &romm_entries, |e| self.build_game_info(e));
        }
        self.bus.emit(Event::LibraryChanged(Runner::Emulation));
    }

    fn publish_file(&self, file: LibraryFile, merge: bool) {
        let romm_entries = if (self.settings)().romm {
            self.romm.visible_entries()
        } else {
            Vec::new()
        };
        library_file::apply(file, &romm_entries, &mut self.state.write(), merge, |e| {
            self.build_game_info(e)
        });
        self.bus.emit(Event::LibraryChanged(Runner::Emulation));
    }

    pub(crate) fn republish(&self) {
        self.mutate_state(|_| {});
    }

    async fn save(&self) -> Result<()> {
        let file = {
            let s = self.state.read();
            LibraryFile {
                entries: s.entries.clone(),
                added: s.added.clone(),
                removed: s.removed.clone(),
                folders: s.folders.clone(),
            }
        };
        let path = self.library_file.clone();
        irori_core::task::spawn_blocking(move || json_store::write(&path, &file))
            .await
            .context("saving the library stopped")?
            .context("Could not save the ROM library")
    }

    /// Scan the ROM folders again and publish the result.
    async fn rescan(&self) -> Result<()> {
        let _one = self.scan_lock.lock().await;
        self.scanning.store(true, Ordering::Relaxed);
        let folders = self.folders();
        let overrides = self.folder_overrides();
        let cache_file = self.cache_file.clone();
        let playlists = self.playlists.clone();
        let result = irori_core::task::spawn_blocking(move || {
            let previous: scan::ScanCache = json_store::read_or_default(&cache_file);
            let scanned = scan::scan(&folders, &overrides, &previous, &playlists, &|_| {});
            if let Err(e) = json_store::write(&cache_file, &scanned.cache) {
                tracing::warn!("saving the ROM scan cache: {e:#}");
            }
            scanned
        })
        .await;
        self.scanning.store(false, Ordering::Relaxed);
        let scanned = result.context("scanning stopped")?;
        tracing::info!(
            "ROM library: {} games, {} files not recognised",
            scanned.entries.len(),
            scanned.unrecognized
        );
        self.mutate_state(|s| {
            s.entries = scanned.entries;
            s.folders = scanned.folders;
        });
        self.save().await?;
        self.watch();
        self.update_covers().await;
        self.launchbox_when_due();
        Ok(())
    }

    /// The entries the library shows.
    fn shown_entries(&self) -> Vec<RomEntry> {
        let mut out: Vec<RomEntry> = {
            let s = self.state.read();
            s.entries
                .iter()
                .chain(&s.added)
                .filter(|e| !s.removed.contains(&e.path))
                .cloned()
                .collect()
        };
        if (self.settings)().romm {
            out.extend(self.romm.visible_entries());
        }
        out
    }

    /// Watch the ROM folders and rescan after changes settle. Re-armed when
    /// the folders change.
    fn watch(&self) {
        use irori_core_io::fs_watch::{self, RecursiveMode};
        let folders = self.folders();
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(f, _)| *f == folders) {
            return;
        }
        *slot = None;
        if folders.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let mut watcher = match fs_watch::subscribe(move |event| {
            if !event.kind.is_access() {
                let _ = tx.send(());
            }
        }) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("watching ROM folders: {e}");
                return;
            }
        };
        for folder in &folders {
            if exo::contains_exo_roots(folder) {
                for dir in exo::watch_dirs(folder) {
                    if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
                        tracing::warn!("watching {}: {e}", dir.display());
                    }
                }
            } else if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
                tracing::warn!("watching {}: {e}", folder.display());
            }
        }
        let me = self.me.clone();
        runtime.spawn(async move {
            while rx.recv().await.is_some() {
                // Let a copy of a whole folder finish before rescanning.
                loop {
                    match tokio::time::timeout(SETTLE, rx.recv()).await {
                        Ok(Some(())) => continue,
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                let Some(store) = me.upgrade() else { return };
                if let Err(e) = store.rescan().await {
                    tracing::warn!("rescanning ROM folders: {e:#}");
                }
            }
        });
        *slot = Some((folders, watcher));
    }

    /// The emulator `settings` chose for a game of `system`, else the
    /// system's default (also when the chosen one is gone: an emulator the
    /// user added and removed). Blocking.
    fn choice_for(&self, system: &str, chosen: &str) -> Option<EngineRef> {
        if let Some(c) =
            EngineRef::parse(chosen).filter(|c| irori_engines::engine(&c.engine).is_some())
        {
            return Some(c);
        }
        let app = (self.settings)();
        let state = irori_engines::state::load();
        irori_engines::default_choice(
            system,
            app.system_engines.get(system).map(String::as_str),
            |c| irori_engines::plays_now(c, &state),
        )
    }
}

pub(crate) fn configured_bios_roots(
    app: &irori_settings_schema::AppSettings,
    system_id: &str,
) -> (Vec<PathBuf>, Option<PathBuf>) {
    let mut roots = Vec::new();
    if !app.bios_folder.trim().is_empty() {
        roots.push(irori_core::paths::expand_home(&app.bios_folder));
    }
    for folder in app.system_bios_folders.values() {
        if !folder.trim().is_empty() {
            let p = irori_core::paths::expand_home(folder);
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    let preferred = app
        .system_bios_folders
        .get(system_id)
        .filter(|s| !s.trim().is_empty())
        .map(|s| irori_core::paths::expand_home(s));
    (roots, preferred)
}

pub(crate) fn precheck_missing_bios(
    manifest: &irori_engines::EngineManifest,
    system_id: &str,
    bios_roots: &[PathBuf],
    preferred_root: Option<&Path>,
    own_settings: bool,
    host: irori_engines::Host,
) -> Result<(), irori_engines::BiosMissing> {
    let will_need_bios = !own_settings
        && !manifest.custom
        && (manifest.kind == irori_engines::EngineKind::Retroarch
            || manifest.bios_dir.get(host.os).is_some());
    if !will_need_bios {
        return Ok(());
    }
    let Some(sys) = systems::get(system_id) else {
        return Ok(());
    };
    let mut index = irori_engines::bios::cached_index();
    let current_roots: Vec<PathBuf> = index
        .all_roots()
        .into_iter()
        .map(Path::to_path_buf)
        .collect();
    if !bios_roots.is_empty()
        && (current_roots != bios_roots || index.is_stale())
        && let Ok(fresh) = irori_engines::bios::scan_roots(bios_roots, &index)
    {
        index = fresh;
    }
    if let Some(pref) = preferred_root {
        irori_core::util::sort_by_key(&mut index.files, |f| !f.path.starts_with(pref));
    }
    irori_engines::BiosMissing::check_for_engine(sys, manifest, &index)
}

#[cfg(test)]
mod flatpak_hud_tests;

#[cfg(test)]
mod tests;
