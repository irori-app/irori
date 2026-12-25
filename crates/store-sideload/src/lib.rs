//! Store backend for apps the user adds manually ("sideloaded" apps): native
//! Linux programs, Windows programs run through Wine/Proton, and web apps.
//!
//! There is no account: [`SideloadStore`] always reports a fixed local user so
//! the store counts as available. The library lives in
//! `<store config dir>/library.json`; the UI edits it through
//! [`SideloadStore::add_app`], [`SideloadStore::edit_app`] and
//! [`SideloadStore::remove_app`].
//!
//! An app whose program is gone (a deleted file, an unmounted drive) is
//! listed as not installed and keeps everything else; the folders holding
//! the programs are watched, so it is installed again as soon as the file
//! is back. [`Store::import`] points an app at its program's new place.
//!
//! Launching: Linux apps run directly with the runtime's wrappers and
//! environment; Windows apps run as `wine exec prefix + exe` with the cwd set
//! to the executable's folder; browser apps open with `xdg-open`, or, when a
//! custom user agent or full screen is requested, in a dedicated app window of
//! an installed Chromium-family browser (`--app`), falling back to Firefox
//! (`--kiosk`, user agent via the profile's `user.js`). Each web app host gets
//! its own browser profile under `browser-profiles/`.

mod app;
mod files;
mod flatpak;
mod heroic;
mod launch;
mod ms_store;
pub mod scan;
mod watch;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, EventBus, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, Notice, NoticeLevel, OpContext, Outcome,
    Paths, RemoveArgs, Runner, SettingsFn, Store, UpdateRequest, UserInfo, json_store,
};
use parking_lot::{Mutex, RwLock};

use app::{AppExtras, LIBRARY_VERSION, LibraryFile, StoredApp, generate_app_name};
pub use app::{SessionTrack, SideloadApp, SideloadPlatform, reconcile_install_folder};
pub use irori_launchers_data::xbox::{
    StoreApp as MsStoreApp, scan_store_apps_windows as list_ms_store_apps,
};

/// How long availability checks wait for a slow or unresponsive filesystem
/// (e.g. a disconnected network share) before reporting the app unavailable.
const AVAILABILITY_TIMEOUT: Duration = Duration::from_secs(3);

/// Changes in a watched folder are let settle this long before programs
/// are looked for again.
const SETTLE: Duration = Duration::from_millis(500);

const NOT_INSTALLABLE: &str = "Apps added manually are not installed or updated by Irori";

/// Copy Heroic's sideloaded apps into Irori's sideload library, keeping apps
/// Irori already has. Call before [`Store::init`] (or call [`Store::refresh`]
/// afterwards) so the running store sees them. Per-app settings (Wine
/// version, prefix, launcher arguments) live in Heroic's `GamesConfig` and are
/// imported with the other game settings, not here.
pub fn import_from_heroic(heroic_config_dir: &Path) -> Result<()> {
    let target = library_file(&Paths::get().store_config_dir(&Runner::Sideload));
    let added = heroic::import_into(heroic_config_dir, &target)?;
    tracing::info!("imported {added} sideloaded apps from Heroic");
    Ok(())
}

/// Copy only unseen Heroic sideloaded apps into Irori's sideload library,
/// updating `seen` with every valid Heroic app ID. Used by background auto-sync.
pub fn import_unseen_from_heroic(
    heroic_config_dir: &Path,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<usize> {
    let target = library_file(&Paths::get().store_config_dir(&Runner::Sideload));
    heroic::import_unseen_into(heroic_config_dir, &target, seen)
}

fn library_file(config_dir: &Path) -> PathBuf {
    config_dir.join("library.json")
}

#[derive(Default)]
struct State {
    /// Single in-memory representation of sideloaded games; [`StoredApp`] is
    /// reconstructed on demand from `games` + `extras` instead of keeping two
    /// copies of every title, description, genre list, and artwork path.
    games: Vec<Arc<GameInfo>>,
    extras: HashMap<String, AppExtras>,
    /// Apps whose program was not found.
    missing: HashSet<String>,
}

impl State {
    fn stored(&self, app_name: &str) -> Option<StoredApp> {
        let game = self.games.iter().find(|g| g.app_name == app_name)?;
        Some(StoredApp::from_game_info(game, self.extras.get(app_name)))
    }

    fn all_stored(&self) -> Vec<StoredApp> {
        self.games
            .iter()
            .map(|g| StoredApp::from_game_info(g, self.extras.get(&g.app_name)))
            .collect()
    }

    /// `(app_name, presence_path)` for every path-checked non-browser app
    /// without cloning full [`StoredApp`] descriptions or artwork strings.
    fn presence_entries(&self) -> Vec<(String, Option<PathBuf>)> {
        self.games
            .iter()
            .filter_map(|g| {
                let install = g.install.as_ref();
                let platform = install
                    .map(|i| i.platform)
                    .or_else(|| g.platforms.first().copied());
                if platform == Some(InstallPlatform::Browser)
                    || g.flatpak_app_id.is_some()
                    || g.ms_store_aumid.is_some()
                {
                    return None;
                }
                let extras = self.extras.get(&g.app_name);
                let install_folder = extras.and_then(|e| {
                    if let Some(dir) = &e.install_folder {
                        Some(dir.clone())
                    } else if e.explicit_install_folder {
                        install
                            .map(|i| i.install_path.as_str())
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from)
                    } else {
                        None
                    }
                });
                let exe = install
                    .map(|i| i.executable.as_str())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from);
                let path = if extras.is_some_and(|e| e.launch_link.is_some()) {
                    install_folder
                } else if extras.is_some_and(|e| e.command.is_some()) {
                    // A command with neither executable nor install folder has
                    // no single file on disk to check, so keep it installed.
                    return exe
                        .or(install_folder)
                        .map(|p| (g.app_name.clone(), Some(p)));
                } else {
                    exe
                };
                Some((g.app_name.clone(), path))
            })
            .collect()
    }

    /// `(app_name, flatpak_id)` for every sideloaded Flatpak entry.
    fn flatpak_entries(&self) -> Vec<(String, String)> {
        self.games
            .iter()
            .filter_map(|g| {
                g.flatpak_app_id
                    .as_ref()
                    .map(|id| (g.app_name.clone(), id.clone()))
            })
            .collect()
    }
}

/// The sideloaded-apps store. Owns `library.json` and the per-host browser
/// profiles of web apps (`browser-profiles/` next to it).
pub struct SideloadStore {
    bus: EventBus,
    settings: SettingsFn,
    library_file: PathBuf,
    profiles_dir: PathBuf,
    state: RwLock<State>,
    /// Serialises read-modify-write cycles of the library file.
    write_lock: tokio::sync::Mutex<()>,
    me: Weak<Self>,
    /// The runtime `init` ran on, for the folder watcher's rechecks.
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    /// Folders holding the programs, and their watcher.
    watcher: Mutex<Option<(BTreeSet<PathBuf>, irori_core::fs_watch::WatchGuard)>>,
}

impl SideloadStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        Self::with_config_dir(
            bus,
            settings,
            Paths::get().store_config_dir(&Runner::Sideload),
        )
    }

    /// Construct a sideload store backed by a specific config directory.
    pub fn with_config_dir(bus: EventBus, settings: SettingsFn, config_dir: PathBuf) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            bus,
            settings,
            library_file: library_file(&config_dir),
            profiles_dir: config_dir.join("browser-profiles"),
            state: RwLock::new(State::default()),
            write_lock: tokio::sync::Mutex::new(()),
            me: me.clone(),
            runtime: Mutex::new(None),
            watcher: Mutex::new(None),
        })
    }

    /// The app as entered by the user, for prefilling the edit dialog.
    pub fn app(&self, app_name: &str) -> Option<SideloadApp> {
        self.stored(app_name).map(|s| s.app)
    }

    /// All sideloaded apps with their library ids, for Library Sync publishing.
    pub fn all_apps(&self) -> Vec<(String, SideloadApp)> {
        self.state
            .read()
            .all_stored()
            .into_iter()
            .map(|s| (s.app_name, s.app))
            .collect()
    }

    /// Add an app synced from another computer, preserving its `app_name` id.
    /// Non-browser entries are stored without a local executable so they stay
    /// marked as not installed until the user locates the local program.
    pub async fn add_synced_app(&self, app_name: String, app: SideloadApp) -> Result<GameId> {
        if !app::is_valid_synced_id(&app_name) {
            bail!("Invalid synced game id");
        }
        let app = app.normalized_synced()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        if apps.iter().any(|a| a.app_name == app_name) {
            return Ok(GameId::new(Runner::Sideload, app_name));
        }
        apps.push(StoredApp {
            app_name: app_name.clone(),
            prefix_name: None,
            app,
        });
        self.commit(apps).await?;
        Ok(GameId::new(Runner::Sideload, app_name))
    }

    /// Update metadata/artwork of an unlinked synced app without requiring a
    /// local executable yet.
    pub async fn edit_synced_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        let app = app.normalized_synced()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        if entry.app.platform != SideloadPlatform::Browser && entry.app.presence_path().is_some() {
            bail!("This app already has a local program");
        }
        entry.app = app;
        self.commit(apps).await
    }

    /// Add an app and return its new library id (a short random id).
    pub async fn add_app(&self, app: SideloadApp) -> Result<GameId> {
        let app = app.normalized()?;
        if app.ms_store_aumid.is_none()
            && let Some(exe) = &app.executable
        {
            ensure_file(exe).await?;
        }
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let app_name = loop {
            let id = generate_app_name();
            if !apps.iter().any(|a| a.app_name == id) {
                break id;
            }
        };
        apps.push(StoredApp {
            app_name: app_name.clone(),
            prefix_name: None,
            app,
        });
        self.commit(apps).await?;
        Ok(GameId::new(Runner::Sideload, app_name))
    }

    /// Replace an app's details, keeping its id.
    pub async fn edit_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        let mut app = app.normalized()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        if app.ms_store_aumid.is_none()
            && let Some(exe) = &app.executable
            && !app::paths_equal_opt(entry.app.executable.as_deref(), Some(exe.as_path()))
        {
            ensure_file(exe).await?;
        }
        // When the executable moved outside the previously stored install folder
        // without the caller explicitly changing `install_folder`, keep
        // `install_folder` consistent with the new executable location.
        if !app::paths_equal_opt(entry.app.executable.as_deref(), app.executable.as_deref())
            && app::paths_equal_opt(
                entry.app.install_folder.as_deref(),
                app.install_folder.as_deref(),
            )
            && entry.app.install_folder.is_some()
        {
            app.install_folder = reconcile_install_folder(
                entry.app.executable.as_deref(),
                app.executable.as_deref(),
                entry.app.install_folder.as_deref(),
                app.launch_link.is_some() || app.ms_store_aumid.is_some(),
            );
        }
        if entry.prefix_name.is_none()
            && entry.app.platform == SideloadPlatform::Windows
            && irori_core::paths::sanitize(&entry.app.title)
                != irori_core::paths::sanitize(&app.title)
        {
            let root = (self.settings)().wine_prefixes_root();
            let old_prefix = root.join(irori_core::paths::sanitize(&entry.app.title));
            let inside_old = [
                entry.app.executable.as_deref(),
                entry.app.install_folder.as_deref(),
                app.executable.as_deref(),
                app.install_folder.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(|p| p.starts_with(&old_prefix));
            let preserve = if inside_old {
                true
            } else {
                let presence = entry.app.presence_path().map(Path::to_path_buf);
                let root_check = root.clone();
                let prefix_check = old_prefix.clone();
                irori_core::task::spawn_blocking(move || {
                    if root_check.is_dir() {
                        files::has_wine_prefix(&prefix_check)
                    } else {
                        // Prefixes root is not mounted/accessible alongside the game:
                        // preserve the old prefix name instead of risking a split.
                        presence.is_some_and(|p| !p.exists())
                    }
                })
                .await
                .unwrap_or(false)
            };
            if preserve {
                entry.prefix_name = Some(entry.app.title.clone());
            }
        }
        entry.app = app;
        self.commit(apps).await
    }

    /// Remove an app from the library. With `delete_files`, also delete its
    /// install folder, unless that folder is shared with another app or is not
    /// clearly the app's own (home, system and launcher folders are refused);
    /// a refused deletion fails before anything changes. The folder of an app
    /// another launcher starts ([`SideloadApp::launch_link`]) is that
    /// launcher's to remove and is always kept.
    pub async fn remove_app(&self, app_name: &str, delete_files: bool) -> Result<()> {
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let index = apps
            .iter()
            .position(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        let to_delete = match apps[index].app.install_dir() {
            Some(dir)
                if delete_files
                    && apps[index].app.launch_link.is_none()
                    && apps[index].app.flatpak_id.is_none()
                    && apps[index].app.ms_store_aumid.is_none() =>
            {
                self.deletable_dir(&dir, &apps, app_name).await?
            }
            _ => None,
        };
        let removed = apps.remove(index);
        self.commit(apps).await?;
        if let Some(dir) = to_delete {
            irori_core::task::spawn_blocking({
                let dir = dir.clone();
                move || irori_core::fs_guard::remove_dir_all(&dir)
            })
            .await?
            .with_context(|| {
                format!(
                    "{} was removed from the library, but deleting {} failed",
                    removed.app.title,
                    dir.display()
                )
            })?;
        }
        Ok(())
    }

    /// The canonical folder to delete, `None` when it no longer exists, or an
    /// error when deleting it would be unsafe.
    async fn deletable_dir(
        &self,
        dir: &Path,
        apps: &[StoredApp],
        app_name: &str,
    ) -> Result<Option<PathBuf>> {
        let canonical = match tokio::fs::canonicalize(dir).await {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("checking {}", dir.display())),
        };
        let home = dirs::home_dir();
        let protected = self.protected_dirs();
        for candidate in [dir, canonical.as_path()] {
            files::check_deletable(candidate, home.as_deref(), &protected)?;
        }
        // Irori's own rule for every recursive delete, Proton's folder too.
        irori_core::fs_guard::ensure_deletable(&canonical, &(self.settings)())?;
        if let Some(other) = apps.iter().find(|a| {
            a.app_name != app_name
                && [a.app.install_dir(), a.app.executable.clone()]
                    .into_iter()
                    .flatten()
                    .any(|p| p.starts_with(dir) || p.starts_with(&canonical))
        }) {
            bail!(
                "Not deleting {} because {} also uses it",
                dir.display(),
                other.app.title
            );
        }
        Ok(Some(canonical))
    }

    fn protected_dirs(&self) -> Vec<PathBuf> {
        let settings = (self.settings)();
        let paths = Paths::get();
        let mut dirs = vec![
            paths.config.clone(),
            paths.data.clone(),
            paths.cache.clone(),
        ];
        dirs.extend(self.library_file.parent().map(Path::to_path_buf));
        for p in [
            &settings.default_install_path,
            &settings.default_wine_prefix_dir,
        ] {
            if !p.is_empty() {
                dirs.push(irori_core::paths::expand_home(p));
            }
        }
        dirs
    }

    fn stored(&self, app_name: &str) -> Option<StoredApp> {
        self.state.read().stored(app_name)
    }

    /// Persist `apps`, publish them and notify. Callers hold `write_lock`.
    async fn commit(&self, apps: Vec<StoredApp>) -> Result<()> {
        let file = LibraryFile {
            version: LIBRARY_VERSION,
            apps,
        };
        let path = self.library_file.clone();
        let file = irori_core::task::spawn_blocking(move || {
            json_store::write(&path, &file)
                .context("Could not save the list of apps added manually")
                .map(|_| file)
        })
        .await??;
        self.publish(file.apps).await;
        self.bus.emit(Event::LibraryChanged(Runner::Sideload));
        Ok(())
    }

    /// Show `apps`, each installed while its program exists.
    async fn publish(&self, apps: Vec<StoredApp>) {
        let missing = missing_programs(&apps).await;
        self.show(apps, missing);
        self.watch();
    }

    fn show(&self, apps: Vec<StoredApp>, missing: HashSet<String>) {
        let mut games = Vec::with_capacity(apps.len());
        let mut extras = HashMap::new();
        for stored in apps {
            let present = !missing.contains(&stored.app_name);
            let (game, extra) = stored.into_game_info_and_extras(present);
            if let Some(extra) = extra {
                extras.insert(game.app_name.clone(), extra);
            }
            games.push(Arc::new(game));
        }
        *self.state.write() = State {
            games,
            extras,
            missing,
        };
    }

    /// Look for every program again; republish and announce when one came
    /// or went.
    async fn recheck(&self) {
        let (entries, flatpaks) = {
            let state = self.state.read();
            (state.presence_entries(), state.flatpak_entries())
        };
        let mut missing = missing_paths(entries).await;
        missing.extend(flatpak::missing_flatpaks(&flatpaks).await);
        if missing == self.state.read().missing {
            return;
        }
        let _write = self.write_lock.lock().await;
        // The list may have changed while looking; look at the current one.
        let (entries, flatpaks) = {
            let state = self.state.read();
            (state.presence_entries(), state.flatpak_entries())
        };
        let mut missing = missing_paths(entries).await;
        missing.extend(flatpak::missing_flatpaks(&flatpaks).await);
        {
            let mut state = self.state.write();
            let updated: Vec<Arc<GameInfo>> = state
                .games
                .iter()
                .map(|g| {
                    let is_browser = g
                        .install
                        .as_ref()
                        .is_some_and(|i| i.platform == InstallPlatform::Browser);
                    let want_installed = is_browser || !missing.contains(&g.app_name);
                    if g.is_installed == want_installed {
                        Arc::clone(g)
                    } else {
                        let mut cloned = (**g).clone();
                        cloned.is_installed = want_installed;
                        Arc::new(cloned)
                    }
                })
                .collect();
            state.games = updated;
            state.missing = missing;
        }
        self.watch();
        self.bus.emit(Event::LibraryChanged(Runner::Sideload));
    }

    /// Watch the folders holding the programs (or, for a folder that is
    /// gone, the nearest one still there) and recheck after changes
    /// settle. Re-armed when the folders change.
    fn watch(&self) {
        use irori_core::fs_watch::{self, RecursiveMode};
        let mut folders: BTreeSet<PathBuf> = self
            .state
            .read()
            .presence_entries()
            .into_iter()
            .filter_map(|(_, p)| p?.parent().map(nearest_existing))
            .flatten()
            .collect();
        if !irori_core::host::is_flatpak() && !self.state.read().flatpak_entries().is_empty() {
            for root in irori_core::flatpak::flatpak_app_roots() {
                if let Some(existing) = nearest_existing(&root) {
                    folders.insert(existing);
                }
            }
        }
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
                tracing::warn!("watching added apps' folders: {e}");
                return;
            }
        };
        for folder in &folders {
            if let Err(e) = watcher.watch(folder, RecursiveMode::NonRecursive) {
                tracing::debug!("watching {}: {e}", folder.display());
            }
        }
        let me = self.me.clone();
        runtime.spawn(async move {
            while rx.recv().await.is_some() {
                loop {
                    match tokio::time::timeout(SETTLE, rx.recv()).await {
                        Ok(Some(())) => continue,
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                let Some(store) = me.upgrade() else { return };
                store.recheck().await;
            }
        });
        *slot = Some((folders, watcher));
    }

    /// Load `library.json`. A corrupt file is moved aside (`library.json.corrupt`)
    /// and reported instead of being silently replaced.
    async fn load(&self) -> Result<()> {
        let path = self.library_file.clone();
        let loaded = irori_core::task::spawn_blocking(move || {
            match json_store::read::<LibraryFile>(&path) {
                Ok(file) => Ok(file.unwrap_or_default()),
                Err(e) => {
                    let backup = path.with_extension("json.corrupt");
                    std::fs::rename(&path, &backup)
                        .with_context(|| format!("moving aside {}", path.display()))?;
                    Err(e.context(format!(
                        "The list of apps added manually was unreadable and was moved to {}",
                        backup.display()
                    )))
                }
            }
        })
        .await?;
        match loaded {
            Ok(file) => {
                self.publish(file.apps).await;
                Ok(())
            }
            Err(e) => {
                tracing::warn!("{e:#}");
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        "Apps added manually could not be loaded",
                    )
                    .message(format!("{e:#}")),
                );
                self.publish(Vec::new()).await;
                Ok(())
            }
        }
    }

    async fn browser_plan(&self, app: &SideloadApp) -> Result<LaunchPlan> {
        let launch = launch::browser_launch(app, &self.profiles_dir, &launch::which_lookup)?;
        if let Some((path, contents)) = launch.user_js {
            if let Some(dir) = path.parent() {
                tokio::fs::create_dir_all(dir)
                    .await
                    .with_context(|| format!("creating browser profile {}", dir.display()))?;
            }
            tokio::fs::write(&path, contents)
                .await
                .with_context(|| format!("writing {}", path.display()))?;
        }
        Ok(LaunchPlan {
            command: launch.command,
            track_wineserver: false,
            watch: None,
        })
    }
}

/// Apps (other than web apps) whose program is not there, or did not answer
/// in time. Checked side by side, so one hung drive costs one timeout.
async fn missing_programs(apps: &[StoredApp]) -> HashSet<String> {
    let mut entries: Vec<(String, Option<PathBuf>)> = Vec::new();
    let mut flatpaks: Vec<(String, String)> = Vec::new();
    for s in apps {
        if s.app.platform == SideloadPlatform::Browser {
            continue;
        }
        if let Some(flatpak_id) = &s.app.flatpak_id {
            flatpaks.push((s.app_name.clone(), flatpak_id.clone()));
            continue;
        }
        if s.app.ms_store_aumid.is_some() {
            continue;
        }
        let path = s.app.presence_path().map(Path::to_path_buf);
        if s.app.command.is_some() && path.is_none() {
            continue;
        }
        entries.push((s.app_name.clone(), path));
    }
    let mut missing = missing_paths(entries).await;
    missing.extend(flatpak::missing_flatpaks(&flatpaks).await);
    missing
}

async fn missing_paths(entries: Vec<(String, Option<PathBuf>)>) -> HashSet<String> {
    let mut checks = tokio::task::JoinSet::new();
    for (name, exe) in entries {
        checks.spawn(async move {
            let present = match exe {
                Some(exe) => matches!(
                    tokio::time::timeout(AVAILABILITY_TIMEOUT, tokio::fs::try_exists(&exe)).await,
                    Ok(Ok(true))
                ),
                None => false,
            };
            (name, present)
        });
    }
    let mut missing = HashSet::new();
    while let Some(result) = checks.join_next().await {
        if let Ok((name, false)) = result {
            missing.insert(name);
        }
    }
    missing
}

/// `dir`, or its nearest ancestor that exists (a drive's mount point).
fn nearest_existing(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(Path::to_path_buf)
}

/// Fail unless `path` is an existing regular file.
async fn ensure_file(path: &Path) -> Result<()> {
    match tokio::time::timeout(AVAILABILITY_TIMEOUT, tokio::fs::metadata(path)).await {
        Ok(Ok(m))
            if m.is_file()
                || (cfg!(target_os = "macos")
                    && m.is_dir()
                    && path.extension().is_some_and(|e| e == "app")) =>
        {
            Ok(())
        }
        Ok(Ok(_)) => bail!("{} is not a file", path.display()),
        Ok(Err(_)) => bail!("{} was not found", path.display()),
        Err(_) => bail!(
            "{} did not respond; is the drive connected?",
            path.display()
        ),
    }
}

/// Add execute permission to a native program that lacks it.
#[cfg(unix)]
async fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return;
    };
    let mode = meta.permissions().mode();
    if mode & 0o111 == 0 {
        let perms = std::fs::Permissions::from_mode(mode | 0o755);
        if let Err(e) = tokio::fs::set_permissions(path, perms).await {
            tracing::warn!("making {} executable: {e}", path.display());
        }
    }
}

#[cfg(not(unix))]
async fn ensure_executable(_path: &Path) {}

#[async_trait]
impl Store for SideloadStore {
    fn runner(&self) -> Runner {
        Runner::Sideload
    }

    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        self.load().await
    }

    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "local".into(),
            display_name: "Local".into(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }

    async fn login(&self, _input: &str) -> Result<UserInfo> {
        self.user().context("no account")
    }

    async fn logout(&self) -> Result<()> {
        Ok(())
    }

    /// Re-read `library.json` (picks up external edits and Heroic imports).
    async fn refresh(&self, _full: bool) -> Result<()> {
        let _write = self.write_lock.lock().await;
        self.load().await?;
        self.bus.emit(Event::LibraryChanged(Runner::Sideload));
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state
            .read()
            .games
            .iter()
            .find(|g| g.app_name == app_name)
            .cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let stored = self
            .stored(app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        Ok(ExtraInfo {
            description: stored.app.description,
            store_url: stored.app.browser_url,
            ..Default::default()
        })
    }

    async fn install_info(
        &self,
        _app_name: &str,
        _platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!(NOT_INSTALLABLE)
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(
        &self,
        _app_name: &str,
        _request: &InstallRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    async fn update(
        &self,
        _app_name: &str,
        _request: &UpdateRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    async fn repair(&self, _app_name: &str, _ctx: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(
            "Apps added manually cannot be verified or repaired".into(),
        ))
    }

    /// Removes the app from the library; `delete_files` also deletes its
    /// install folder (see [`SideloadStore::remove_app`]). The Wine prefix is
    /// removed by the services layer.
    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        self.remove_app(app_name, args.delete_files).await
    }

    /// Register an existing program. `path` is the executable, or a folder
    /// containing exactly one likely executable. An existing `app_name` is
    /// re-pointed at the new location (a folder re-roots its executable);
    /// otherwise a new app is added under `app_name` (or a generated id when
    /// empty), titled after the file or folder.
    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        let platform = SideloadPlatform::from_install_platform(platform)
            .filter(|p| *p != SideloadPlatform::Browser)
            .context("Only Windows and Linux programs can be imported")?;
        let meta = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("{} was not found", path.display()))?;
        let existing = self.stored(app_name);
        let (executable, install_folder) = if meta.is_file() {
            (path.to_path_buf(), None)
        } else {
            let rerooted = existing.as_ref().and_then(|s| {
                let old_dir = s.app.install_dir()?;
                let rel = s.app.executable.as_deref()?.strip_prefix(&old_dir).ok()?;
                Some(path.join(rel)).filter(|p| p.is_file())
            });
            let exe = match rerooted {
                Some(exe) => exe,
                None => {
                    let dir = path.to_path_buf();
                    irori_core::task::spawn_blocking(move || {
                        files::find_single_executable(&dir, platform)
                    })
                    .await?
                    .with_context(|| {
                        format!("Choose the program to run inside {}", path.display())
                    })?
                }
            };
            (exe, Some(path.to_path_buf()))
        };
        let app = match existing {
            Some(stored) => SideloadApp {
                executable: Some(executable),
                platform,
                install_folder,
                ..stored.app
            },
            None => {
                let named = if meta.is_file() {
                    executable.as_path()
                } else {
                    path
                };
                let title = named
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Imported app".into());
                SideloadApp {
                    title,
                    executable: Some(executable),
                    platform,
                    install_folder,
                    ..Default::default()
                }
            }
        }
        .normalized()?;

        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        match apps.iter_mut().find(|a| a.app_name == app_name) {
            Some(entry) => entry.app = app,
            None => apps.push(StoredApp {
                app_name: if app_name.is_empty() {
                    generate_app_name()
                } else {
                    app_name.to_string()
                },
                prefix_name: None,
                app,
            }),
        }
        self.commit(apps).await
    }

    /// Re-root the app at `path`: an executable inside the old install folder
    /// keeps its relative location.
    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        let old_dir = entry
            .app
            .install_dir()
            .context("This app has no install folder")?;
        if let Some(exe) = &entry.app.executable
            && let Ok(rel) = exe.strip_prefix(&old_dir)
        {
            entry.app.executable = Some(path.join(rel));
        }
        if entry.app.install_folder.is_some() {
            entry.app.install_folder = Some(path.to_path_buf());
        }
        self.commit(apps).await
    }

    fn supports_executable_picker(&self) -> bool {
        true
    }

    async fn executable_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<irori_core::ExecutableCandidate>> {
        let stored = self
            .stored(app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        if stored.app.platform == SideloadPlatform::Browser
            || stored.app.launch_link.is_some()
            || stored.app.flatpak_id.is_some()
            || stored.app.ms_store_aumid.is_some()
        {
            return Ok(Vec::new());
        }
        let Some(dir) = stored.app.install_dir() else {
            return Ok(Vec::new());
        };
        let title = stored.app.title.clone();
        let det = irori_core::task::spawn_blocking(move || {
            let opts = irori_core::DetectOptions {
                title,
                platform: None,
                check_itch_manifest: true,
                check_desktop_manifests: true,
                skip_dosbox_scummvm: false,
                ..Default::default()
            };
            irori_core::exe_detect::detect(&dir, &opts)
        })
        .await
        .context("scanning sideloaded game folder")?;
        Ok(det.candidates)
    }

    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        let stored = self
            .stored(app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        let dir = stored
            .app
            .install_dir()
            .context("This app has no install folder")?;
        let resolved: (PathBuf, SideloadPlatform) = match executable
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(chosen) => {
                let p = PathBuf::from(&chosen);
                let abs = if p.is_absolute() { p } else { dir.join(&p) };
                let lower = abs
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                let plat = if lower.ends_with(".exe")
                    || lower.ends_with(".bat")
                    || cfg!(target_os = "windows")
                {
                    SideloadPlatform::Windows
                } else if lower.ends_with(".app") || cfg!(target_os = "macos") {
                    SideloadPlatform::Mac
                } else {
                    SideloadPlatform::Linux
                };
                (abs, plat)
            }
            None => {
                let title = stored.app.title.clone();
                let scan_dir = dir.clone();
                let det = irori_core::task::spawn_blocking(move || {
                    let opts = irori_core::DetectOptions {
                        title,
                        platform: None,
                        check_itch_manifest: true,
                        check_desktop_manifests: true,
                        skip_dosbox_scummvm: false,
                        ..Default::default()
                    };
                    irori_core::exe_detect::detect(&scan_dir, &opts)
                })
                .await
                .context("scanning sideloaded game folder")?;
                let best = det
                    .best
                    .context("No runnable executable found in the install folder")?;
                let plat = match best.platform {
                    irori_core::InstallPlatform::Windows => SideloadPlatform::Windows,
                    irori_core::InstallPlatform::Mac => SideloadPlatform::Mac,
                    irori_core::InstallPlatform::Linux => SideloadPlatform::Linux,
                    irori_core::InstallPlatform::Browser => SideloadPlatform::Browser,
                };
                (dir.join(best.rel_path), plat)
            }
        };
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        let old_exe = entry.app.executable.clone();
        let old_install = entry.app.install_folder.clone();
        entry.app.executable = Some(resolved.0);
        entry.app.platform = resolved.1;
        if old_install.is_some() {
            entry.app.install_folder = reconcile_install_folder(
                old_exe.as_deref(),
                entry.app.executable.as_deref(),
                old_install.as_deref(),
                entry.app.launch_link.is_some(),
            );
        }
        self.commit(apps).await
    }

    /// Browser apps are available when they have an address; others when the
    /// executable exists. Never waits longer than a few seconds, even on a
    /// hung network mount.
    async fn is_available(&self, app_name: &str) -> bool {
        let Some(stored) = self.stored(app_name) else {
            return false;
        };
        if let Some(flatpak_id) = &stored.app.flatpak_id {
            if irori_core::host::is_flatpak() && !irori_core::host::can_spawn_host().await {
                // Let `launch` surface the actionable Flatpak override message
                // instead of a generic "game files missing" error.
                return true;
            }
            return flatpak::is_flatpak_available(flatpak_id)
                .await
                .unwrap_or(false);
        }
        if stored.app.ms_store_aumid.is_some() {
            return true;
        }
        match (
            stored.app.platform,
            stored.app.presence_path().map(Path::to_path_buf),
        ) {
            (SideloadPlatform::Browser, _) => stored.app.browser_url.is_some(),
            (_, None) if stored.app.command.is_some() => true,
            (_, Some(exe)) => matches!(
                tokio::time::timeout(AVAILABILITY_TIMEOUT, tokio::fs::try_exists(&exe)).await,
                Ok(Ok(true))
            ),
            (_, None) => false,
        }
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let stored = self
            .stored(app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        let app = &stored.app;
        if app.platform == SideloadPlatform::Browser {
            return self.browser_plan(app).await;
        }
        if let Some(aumid) = &app.ms_store_aumid {
            return ms_store::launch_app(aumid, app, &request.settings).await;
        }
        if let Some(link) = &app.launch_link {
            let folder = app
                .install_folder
                .as_deref()
                .context("This game has no install folder; edit it and choose one")?;
            return launch::link_plan(link, folder);
        }
        if let Some(flatpak_id) = &app.flatpak_id {
            anyhow::ensure!(
                irori_core::HostPlatform::current() == irori_core::HostPlatform::Linux,
                "Flatpak apps are supported on Linux only"
            );
            let in_flatpak = irori_core::host::is_flatpak();
            if in_flatpak && !irori_core::host::can_spawn_host().await {
                bail!(
                    "Irori's Flatpak needs permission to launch host Flatpaks. Run `{}` and restart Irori.",
                    irori_core::flatpak::FLATPAK_HOST_OVERRIDE_CMD
                );
            }
            let args = launch::launch_args(app, request);
            let cwd = irori_core::flatpak::resolve_cwd(flatpak_id, &request.settings.working_dir);
            let track = launch::effective_track(&app.track, &request.settings);
            let watch = launch::watch_for_track(&track);
            return Ok(flatpak::flatpak_plan(
                flatpak_id,
                args,
                cwd.as_deref(),
                &request.environment,
                watch,
                in_flatpak,
            ));
        }
        anyhow::ensure!(
            irori_core::HostPlatform::current().supports(app.platform.install_platform()),
            "This app was built for a different operating system"
        );
        let track = launch::effective_track(&app.track, &request.settings);
        let watch = launch::watch_for_track(&track);
        // The alternative executable setting wins over the command, as it
        // wins over the app's own program.
        if request.settings.target_exe.trim().is_empty()
            && let Some((program, command_args)) = app.command_line()
        {
            let dir = match app.install_dir() {
                Some(dir) => {
                    anyhow::ensure!(
                        tokio::fs::try_exists(&dir).await.unwrap_or(false),
                        "{} was not found",
                        dir.display()
                    );
                    Some(dir)
                }
                None => dirs::home_dir(),
            };
            let args = launch::launch_args(app, request);
            let mut plan = launch::command_plan(
                &program,
                command_args,
                args,
                dir.as_deref(),
                &request.environment,
            );
            plan.watch = watch;
            return Ok(plan);
        }
        let exe = launch::resolve_executable(app, &request.settings.target_exe)
            .context("This app has no executable; edit it and choose one")?;
        ensure_file(&exe).await?;
        let args = launch::launch_args(app, request);
        let mut plan = match app.platform {
            // A native replacement program set for the app runs directly.
            p if !p.install_platform().needs_wine() || request.environment.without_wine => {
                ensure_executable(&exe).await;
                launch::native_plan(&exe, args, &request.environment)
            }
            _ => launch::wine_plan(&exe, args, &request.environment)?,
        };
        plan.watch = watch;
        Ok(plan)
    }
}

#[cfg(test)]
mod tests;
