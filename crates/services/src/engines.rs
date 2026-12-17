//! Emulators for the UI: the engines Irori knows, their installations,
//! downloadable versions, installs, updates and removals, RetroArch cores,
//! each system's default emulator and BIOS status, starting one without a
//! game, and the usual ROM folders found on this computer. Every change
//! emits [`Event::EnginesChanged`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{Event, OpContext};
use irori_engines::bios::{self, BiosIndex, SystemBios};
use irori_engines::custom::CustomEngine;
use irori_engines::releases::{self, Release};
use irori_engines::rom_sources::{self, Plan as RomPlan, RomSource};
use irori_engines::state::{CoreInstall, ManagedInstall};
use irori_engines::{
    EngineManifest, EngineRef, Host, Installation, discovery, flatpak, install, retroarch,
};

use crate::Backend;

/// How long an emulator opened on its own has to fail at start for the
/// failure to reach the user (a missing library, a bad program).
const OPEN_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// One engine with what this computer has of it.
#[derive(Debug, Clone)]
pub struct EngineStatus {
    pub manifest: Arc<EngineManifest>,
    /// Best first.
    pub installations: Vec<Installation>,
    /// The installation used unless a game says otherwise.
    pub default: Option<String>,
    /// Installed cores, by id (RetroArch).
    pub cores: Vec<(String, CoreInstall)>,
    /// User-scope Flathub app ID installed by Irori for this engine, if any.
    pub managed_flatpak: Option<String>,
}

impl EngineStatus {
    pub fn is_installed(&self) -> bool {
        !self.installations.is_empty()
    }

    /// The installation games use by default.
    pub fn default_installation(&self) -> Option<&Installation> {
        self.default
            .as_deref()
            .and_then(|d| self.installations.iter().find(|i| i.id() == d))
            .or_else(|| self.installations.first())
    }

    /// The newest managed version installed.
    pub fn newest_managed(&self) -> Option<&str> {
        self.installations
            .iter()
            .filter_map(|i| i.version.as_deref())
            .max_by(|a, b| releases::compare_versions(a, b))
    }

    pub fn has_core(&self, core: &str) -> bool {
        self.cores.iter().any(|(id, _)| id == core)
    }

    /// Whether `core` is one Irori installed, and so one it may remove. A
    /// core from the user's own RetroArch folder is never deleted.
    pub fn core_removable(&self, core: &str) -> bool {
        self.cores
            .iter()
            .any(|(id, c)| id == core && retroarch::is_managed_core_path(&c.path))
    }

    /// Whether `choice` can play right now: the engine is installed and,
    /// for RetroArch, so is the core.
    pub fn plays(&self, choice: &EngineRef) -> bool {
        self.is_installed() && choice.core.as_deref().is_none_or(|c| self.has_core(c))
    }
}

/// Irori's cores plus the ones in the default RetroArch's own cores folder
/// (see [`retroarch::own_cores`]), which win when both have
/// a core, as they are the ones that RetroArch plays with.
fn with_own_cores(
    irori_cores: &[(String, CoreInstall)],
    installations: &[Installation],
    default: Option<&str>,
) -> Vec<(String, CoreInstall)> {
    let in_use = default
        .and_then(|d| installations.iter().find(|i| i.id() == d))
        .or_else(|| installations.first());
    let own = in_use.map(retroarch::own_cores).unwrap_or_default();
    let mut cores: Vec<(String, CoreInstall)> = irori_cores
        .iter()
        .filter(|(id, _)| !own.iter().any(|(own_id, _)| own_id == id))
        .cloned()
        .collect();
    cores.extend(own.into_iter().map(|(id, path)| {
        (
            id,
            CoreInstall {
                path,
                date: String::new(),
                size: 0,
            },
        )
    }));
    cores
}

impl Backend {
    /// Every engine with its installations (discovery reads the disk).
    pub async fn engine_statuses(&self) -> Vec<EngineStatus> {
        self.spawn_blocking(|| {
            let state = irori_engines::state::load();
            let cores: Vec<(String, CoreInstall)> = state
                .cores
                .iter()
                .filter(|(_, c)| c.path.exists())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            irori_engines::engines()
                .iter()
                .map(|m| {
                    let installations = discovery::find(m, &state);
                    let default = state.preferred.get(&m.id).cloned();
                    let managed_flatpak = installations.iter().find_map(|i| {
                        let app_id = i.flatpak.as_deref()?;
                        state
                            .managed_flatpaks
                            .contains(app_id)
                            .then(|| app_id.to_string())
                    });
                    let cores = if m.kind == irori_engines::EngineKind::Retroarch {
                        with_own_cores(&cores, &installations, default.as_deref())
                    } else {
                        Vec::new()
                    };
                    EngineStatus {
                        installations,
                        default,
                        cores,
                        managed_flatpak,
                        manifest: m.clone(),
                    }
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Downloadable versions of `engine`, newest first.
    pub async fn engine_releases(&self, engine: &str, refresh: bool) -> Result<Vec<Release>> {
        let check = if refresh {
            irori_core::github_releases::CheckKind::Manual
        } else {
            irori_core::github_releases::CheckKind::Automatic
        };
        self.engine_releases_with_kind(engine, refresh, check).await
    }

    /// Downloadable versions of `engine`, with an explicit [`irori_core::github_releases::CheckKind`] for
    /// GitHub's shared API rate-limit budget.
    pub async fn engine_releases_with_kind(
        &self,
        engine: &str,
        refresh: bool,
        check: irori_core::github_releases::CheckKind,
    ) -> Result<Vec<Release>> {
        let manifest = irori_engines::engine(engine).context("unknown emulator")?;
        releases::list_with_kind(&manifest, refresh, check).await
    }

    /// Load pre-resolved downloadable releases for every engine supported on
    /// this host using a single conditional fetch of `releases-index.v2.json`.
    /// Falls back to direct per-engine forge fetches only on manual `refresh`
    /// or when the user placed a local manifest override (`<config>/engines/<id>.json`).
    pub async fn all_engine_releases(&self, refresh: bool) -> HashMap<String, Vec<Release>> {
        let host = Host::current();
        let allow_network = !self.isolated && self.is_online();
        let index = if allow_network {
            match irori_engines::catalog::fetch_releases_index(refresh).await {
                Ok(index) => Some(index),
                Err(e) => {
                    tracing::debug!("releases-index.v2.json unavailable: {e:#}");
                    irori_engines::catalog::cached_releases_index()
                }
            }
        } else {
            irori_engines::catalog::cached_releases_index()
        };
        let mut out = HashMap::new();
        for m in irori_engines::engines()
            .iter()
            .filter(|m| m.downloadable_on(host))
        {
            let overridden = irori_engines::catalog::has_user_override(&m.id);
            if allow_network
                && (refresh || overridden)
                && let Ok(list) = self.engine_releases(&m.id, refresh).await
            {
                out.insert(m.id.clone(), list);
                continue;
            }
            if let Some(list) = index.as_ref().and_then(|idx| idx.releases_for(&m.id, host)) {
                out.insert(m.id.clone(), list.to_vec());
            } else if let Some(list) = releases::cached(&m.id) {
                out.insert(m.id.clone(), list);
            }
        }
        out
    }

    /// Install `release` (the newest when `None`). With `make_default`, games
    /// that don't pin a version switch to it (the Update button). Falls back to
    /// a user-scope Flathub install on Linux when no direct portable download
    /// exists for this host.
    pub async fn install_engine(
        &self,
        engine: &str,
        release: Option<Release>,
        make_default: bool,
        ctx: &OpContext,
    ) -> Result<Option<ManagedInstall>> {
        let manifest = irori_engines::engine(engine).context("unknown emulator")?;
        let host = Host::current();
        if release.is_none()
            && manifest.installable_via_flatpak(host, flatpak::is_available())
            && let Some(app_id) = manifest.flatpak_id()
        {
            let ok = flatpak::install(&manifest, app_id, ctx).await?;
            if ok && make_default {
                let id = engine.to_string();
                self.spawn_blocking(move || install::set_preferred(&id, "flatpak"))
                    .await
                    .context("saving the default")??;
            }
            self.bus.emit(Event::EnginesChanged);
            return Ok(ok.then(|| ManagedInstall {
                version: "Flathub".to_string(),
                dir: PathBuf::new(),
                program: PathBuf::from("flatpak"),
                size: 0,
                installed_at: String::new(),
                url: format!("https://flathub.org/apps/{app_id}"),
            }));
        }
        let release = match release {
            Some(r) => r,
            None => releases::list(&manifest, false)
                .await?
                .into_iter()
                .next()
                .with_context(|| format!("{} has no download for this computer", manifest.name))?,
        };
        let installed = install::install(&manifest, &release, ctx).await;
        if let Ok(Some(i)) = &installed
            && make_default
        {
            let (id, version) = (engine.to_string(), format!("managed:{}", i.version));
            self.spawn_blocking(move || install::set_preferred(&id, &version))
                .await
                .context("saving the default")??;
        }
        self.bus.emit(Event::EnginesChanged);
        installed
    }

    /// Delete a managed version of `engine`.
    pub async fn remove_engine_version(&self, engine: &str, version: &str) -> Result<()> {
        let result = install::remove(engine, version, &self.settings.app()).await;
        self.bus.emit(Event::EnginesChanged);
        result
    }

    /// Uninstall a user-scope Flathub emulator installed by Irori.
    pub async fn remove_flatpak_engine(&self, engine: &str, app_id: &str) -> Result<()> {
        let result = flatpak::uninstall(engine, app_id).await;
        self.bus.emit(Event::EnginesChanged);
        result
    }

    /// Use `installation` (an [`Installation::id`]) for games of `engine`
    /// that don't pin one.
    pub async fn set_engine_default(&self, engine: &str, installation: &str) -> Result<()> {
        let (e, i) = (engine.to_string(), installation.to_string());
        self.spawn_blocking(move || install::set_preferred(&e, &i))
            .await
            .context("saving the default")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Use the program at `path` for `engine`, or stop using one.
    pub async fn set_engine_program(&self, engine: &str, path: Option<PathBuf>) -> Result<()> {
        if let Some(p) = &path {
            anyhow::ensure!(p.exists(), "{} does not exist", p.display());
        }
        let e = engine.to_string();
        self.spawn_blocking(move || install::set_custom(&e, path.as_deref()))
            .await
            .context("saving the program")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Save an emulator of the user's own (a new one when `id` is `None`)
    /// and use its program by default. Returns its id.
    pub async fn save_custom_engine(
        &self,
        id: Option<String>,
        def: CustomEngine,
    ) -> Result<String> {
        let id = self
            .spawn_blocking(move || {
                let id = irori_engines::custom::save(id.as_deref(), &def)?;
                install::set_preferred(&id, "custom")?;
                anyhow::Ok(id)
            })
            .await
            .context("saving the emulator stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(id)
    }

    /// Forget the emulator `id` the user added, and stop using it as a
    /// system's default. Games that chose it fall back to the default.
    pub async fn remove_custom_engine(&self, id: &str) -> Result<()> {
        let engine = id.to_string();
        self.spawn_blocking(move || irori_engines::custom::remove(&engine))
            .await
            .context("removing the emulator stopped")??;
        self.settings.update_app(|app| {
            app.system_engines
                .retain(|_, choice| EngineRef::parse(choice).is_none_or(|c| c.engine != id));
        });
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Start `engine` without a game (its default installation, with the
    /// settings the global defaults give games). Its output goes to
    /// `engine-<id>.log`; one that ends with an error within a few seconds
    /// fails here, so the user hears why.
    pub async fn open_engine(&self, engine: &str) -> Result<()> {
        let manifest = irori_engines::engine(engine).context("unknown emulator")?;
        let app = self.settings.app();
        let defaults = &app.game;
        let values_set: serde_json::Map<String, serde_json::Value> = defaults
            .engine_options
            .get(&manifest.id)
            .cloned()
            .unwrap_or_default();
        let own_settings = defaults.engine_own_settings;
        let m = manifest.clone();
        let spec = self
            .spawn_blocking(move || -> Result<_> {
                let state = irori_engines::state::load();
                let installs = discovery::find(&m, &state);
                let installation = irori_engines::launch::resolve(
                    &m,
                    &installs,
                    None,
                    state.preferred.get(&m.id).map(String::as_str),
                )?;
                let values = m.option_values(&values_set.into_iter().collect());
                irori_engines::open::command(&m, installation, &values, own_settings)
            })
            .await
            .context("starting the emulator stopped")??;
        let log = irori_core::Paths::get()
            .logs_dir()
            .join(format!("engine-{}.log", manifest.id));
        let mut child = irori_core::process::spawn(&spec, Some(&log))
            .with_context(|| format!("starting {}", manifest.name))?;
        match tokio::time::timeout(OPEN_GRACE, child.wait()).await {
            Ok(Ok(status)) if !status.success() => anyhow::bail!(
                "{} stopped at once ({status}); its log is {}",
                manifest.name,
                log.display()
            ),
            Ok(_) => {}
            // Still running, as it should: reap it whenever it ends.
            Err(_) => {
                self.spawn(async move {
                    let _ = child.wait().await;
                });
            }
        }
        Ok(())
    }

    /// Download a RetroArch core.
    pub async fn install_core(&self, core: &str, ctx: &OpContext) -> Result<Option<CoreInstall>> {
        let result = retroarch::install_core(core, ctx).await;
        self.bus.emit(Event::EnginesChanged);
        result
    }

    pub async fn remove_core(&self, core: &str) -> Result<()> {
        let result = retroarch::remove_core(core).await;
        self.bus.emit(Event::EnginesChanged);
        result
    }

    /// The emulator a game of `system` plays with when it names none: the
    /// user's choice for the system, else the first recommended emulator
    /// that is installed, else the first recommended one.
    pub fn system_engine(&self, system: &str, statuses: &[EngineStatus]) -> Option<EngineRef> {
        let app = self.settings.app();
        irori_engines::default_choice(
            system,
            app.system_engines.get(system).map(String::as_str),
            |c| {
                statuses
                    .iter()
                    .any(|s| s.manifest.id == c.engine && s.plays(c))
            },
        )
    }

    /// Make `choice` the default emulator of `system` (`None`: Irori's
    /// recommendation).
    pub fn set_system_engine(&self, system: &str, choice: Option<&EngineRef>) {
        self.settings.update_app(|app| match choice {
            Some(c) => {
                app.system_engines.insert(system.to_string(), c.to_string());
            }
            None => {
                app.system_engines.remove(system);
            }
        });
        self.bus.emit(Event::EnginesChanged);
    }

    /// All configured BIOS directories: the optional shared folder followed by
    /// each unique per-system BIOS folder.
    fn configured_bios_roots(&self) -> Vec<PathBuf> {
        let app = self.settings.app();
        let mut roots: Vec<PathBuf> = Vec::new();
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
        roots
    }

    /// BIOS status of every system from the saved index.
    pub async fn bios_statuses(&self) -> Vec<SystemBios> {
        let app = self.settings.app();
        let roots = self.configured_bios_roots();
        let per_system: std::collections::BTreeMap<String, PathBuf> = app
            .system_bios_folders
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), irori_core::paths::expand_home(v)))
            .collect();
        self.spawn_blocking(move || {
            let mut index = bios::cached_index();
            if index.is_stale() && !roots.is_empty() {
                match bios::scan_roots(&roots, &index) {
                    Ok(fresh) => index = fresh,
                    Err(e) => tracing::warn!("refreshing stale BIOS index: {e:#}"),
                }
            }
            irori_engines::systems::all()
                .iter()
                .map(|s| {
                    bios::status_with_root(s, &index, per_system.get(&s.id).map(PathBuf::as_path))
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Index the BIOS folder `root` again (only new or changed files are
    /// hashed), keeping any other configured BIOS folders in the index.
    pub async fn rescan_bios(&self, root: PathBuf) -> Result<BiosIndex> {
        let mut roots = self.configured_bios_roots();
        if !root.as_os_str().is_empty() && !roots.contains(&root) {
            roots.insert(0, root);
        }
        self.rescan_bios_roots(roots).await
    }

    /// Index every configured BIOS folder (shared + per-system).
    pub async fn rescan_all_bios(&self) -> Result<BiosIndex> {
        let roots = self.configured_bios_roots();
        self.rescan_bios_roots(roots).await
    }

    async fn rescan_bios_roots(&self, roots: Vec<PathBuf>) -> Result<BiosIndex> {
        let index = self
            .spawn_blocking(move || {
                let previous = bios::cached_index();
                bios::scan_roots(&roots, &previous)
            })
            .await
            .context("scanning stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(index)
    }
}

impl Backend {
    /// Add a ROM folder and scan it.
    pub async fn add_rom_folder(&self, folder: PathBuf) -> Result<()> {
        anyhow::ensure!(folder.is_dir(), "{} is not a folder", folder.display());
        let text = folder.display().to_string();
        self.settings.update_app(|s| {
            if !s.rom_folders.contains(&text) {
                s.rom_folders.push(text);
            }
        });
        self.refresh_store(irori_core::Runner::Emulation, false)
            .await
    }

    /// Add several ROM folders and scan once. Folders that are gone are
    /// left out.
    pub async fn add_rom_folders(&self, folders: Vec<PathBuf>) -> Result<()> {
        let folders = self
            .spawn_blocking(move || {
                folders
                    .into_iter()
                    .filter(|f| f.is_dir())
                    .collect::<Vec<_>>()
            })
            .await
            .context("checking the folders stopped")?;
        anyhow::ensure!(
            !folders.is_empty(),
            "none of these folders is there anymore"
        );
        self.settings.update_app(|s| {
            for folder in &folders {
                let text = folder.display().to_string();
                if !s.rom_folders.contains(&text) {
                    s.rom_folders.push(text);
                }
            }
        });
        self.refresh_store(irori_core::Runner::Emulation, false)
            .await
    }

    /// The usual ROM folders on this computer (EmuDeck's, RetroDECK's, a
    /// `ROMs` folder, at home and at the top of other disks) and what
    /// adding them would add: only systems an emulator here plays or Irori
    /// can download, and nothing the library already scans. Only reads.
    pub async fn rom_sources(&self) -> (Vec<RomSource>, RomPlan) {
        let existing: Vec<PathBuf> = self
            .settings
            .app()
            .rom_folders
            .iter()
            .map(PathBuf::from)
            .collect();
        self.spawn_blocking(move || {
            let home = dirs::home_dir().unwrap_or_default();
            let sources = rom_sources::find(&home, &rom_sources::mount_roots());
            if sources.is_empty() {
                return (sources, RomPlan::default());
            }
            let state = irori_engines::state::load();
            let host = irori_engines::Host::current();
            let usable: Vec<Arc<EngineManifest>> = irori_engines::engines()
                .iter()
                .filter(|m| m.downloadable_on(host) || !discovery::find(m, &state).is_empty())
                .cloned()
                .collect();
            let playable = |system: &str| {
                let listed = irori_engines::systems::get(system)
                    .map(|s| s.engines.clone())
                    .unwrap_or_default();
                usable.iter().any(|m| {
                    m.systems.iter().any(|s| s == system)
                        || listed
                            .iter()
                            .filter_map(|e| EngineRef::parse(e))
                            .any(|e| e.engine == m.id)
                })
            };
            let plan = rom_sources::plan(&sources, &existing, playable);
            (sources, plan)
        })
        .await
        .unwrap_or_default()
    }

    /// Stop scanning a ROM folder; its games leave the library. Files stay.
    pub async fn remove_rom_folder(&self, folder: &str) -> Result<()> {
        let removed = irori_core::paths::expand_home(folder);
        self.settings.update_app(|s| {
            s.rom_folders.retain(|f| f != folder);
            let remaining: Vec<PathBuf> = s
                .rom_folders
                .iter()
                .map(|f| irori_core::paths::expand_home(f))
                .collect();
            s.rom_folder_systems.retain(|path, _| {
                let p = irori_core::paths::expand_home(path);
                !p.starts_with(&removed) || remaining.iter().any(|r| p.starts_with(r))
            });
        });
        self.refresh_store(irori_core::Runner::Emulation, false)
            .await
    }

    /// Override the detected console system for a ROM folder (or subfolder),
    /// or clear the override (`None`) to return to automatic detection, then
    /// rescan the ROM library.
    pub async fn set_rom_folder_system(
        &self,
        folder: PathBuf,
        system: Option<String>,
    ) -> Result<()> {
        if let Some(id) = system.as_deref() {
            anyhow::ensure!(
                irori_engines::systems::get(id).is_some(),
                "Irori does not know the system {id}"
            );
        }
        let key = folder.display().to_string();
        let expanded = irori_core::paths::expand_home(&key);
        self.settings.update_app(|s| {
            // Remove any equivalent entry (for example unexpanded `~/...`) so
            // there is only one override per folder.
            s.rom_folder_systems
                .retain(|k, _| k != &key && irori_core::paths::expand_home(k) != expanded);
            if let Some(id) = system {
                s.rom_folder_systems.insert(key, id);
            }
        });
        self.refresh_store(irori_core::Runner::Emulation, false)
            .await
    }

    /// Use `folder` as the shared BIOS folder and index all configured BIOS folders.
    pub async fn set_bios_folder(&self, folder: PathBuf) -> Result<BiosIndex> {
        anyhow::ensure!(folder.is_dir(), "{} is not a folder", folder.display());
        let text = folder.display().to_string();
        self.settings.update_app(|s| s.bios_folder = text);
        self.rescan_all_bios().await
    }

    /// Clear the shared BIOS folder and re-index any remaining per-system folders.
    pub async fn clear_bios_folder(&self) -> Result<BiosIndex> {
        self.settings.update_app(|s| s.bios_folder.clear());
        self.rescan_all_bios().await
    }

    /// Save `folder` as the BIOS folder for a specific console (`system_id`) and
    /// index all configured BIOS folders.
    pub async fn set_system_bios_folder(
        &self,
        system_id: String,
        folder: PathBuf,
    ) -> Result<BiosIndex> {
        anyhow::ensure!(folder.is_dir(), "{} is not a folder", folder.display());
        let text = folder.display().to_string();
        self.settings.update_app(|s| {
            s.system_bios_folders.insert(system_id, text);
        });
        self.rescan_all_bios().await
    }

    /// Clear the per-console BIOS folder for `system_id` and re-index remaining folders.
    pub async fn clear_system_bios_folder(&self, system_id: &str) -> Result<BiosIndex> {
        self.settings.update_app(|s| {
            s.system_bios_folders.remove(system_id);
        });
        self.rescan_all_bios().await
    }

    /// Copy individual BIOS file(s) into Irori's managed folder for `system_id`,
    /// save that folder for the console, and re-index all configured BIOS folders.
    pub async fn import_system_bios_files(
        &self,
        system_id: String,
        files: Vec<PathBuf>,
    ) -> Result<BiosIndex> {
        let id = system_id.clone();
        let dest = self
            .spawn_blocking(move || bios::import_files_for_system(&id, &files))
            .await
            .context("importing BIOS files stopped")??;
        self.set_system_bios_folder(system_id, dest).await
    }

    /// Detect existing BIOS folders on this computer (EmuDeck, RetroDECK,
    /// standalone emulators, or `BIOS` folders) not yet configured in Irori.
    pub async fn detected_bios_folders(&self) -> Vec<bios::DetectedBiosFolder> {
        let existing = self.configured_bios_roots();
        self.spawn_blocking(move || bios::detect_bios_folders(&existing))
            .await
            .unwrap_or_default()
    }

    /// Emulated games in the library per system id.
    pub fn emulated_counts(&self) -> std::collections::BTreeMap<String, usize> {
        let mut out = std::collections::BTreeMap::new();
        for g in self.library().all_games() {
            if let Some(system) = &g.system {
                *out.entry(system.clone()).or_insert(0) += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_engines::Origin;

    #[test]
    fn with_own_cores_prefers_portable_cores_and_marks_only_irori_cores_removable() {
        let Some(swan) = retroarch::core_file("swanstation") else {
            return;
        };
        let Some(mgba) = retroarch::core_file("mgba") else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let portable_cores = tmp.path().join("cores");
        std::fs::create_dir_all(&portable_cores).unwrap();
        let own_swan = portable_cores.join(&swan);
        std::fs::write(&own_swan, b"own").unwrap();

        let irori_swan = retroarch::cores_dir().join(&swan);
        let irori_mgba = retroarch::cores_dir().join(&mgba);
        let irori_cores = vec![
            (
                "swanstation".into(),
                CoreInstall {
                    path: irori_swan,
                    date: "2026-10-01".into(),
                    size: 10,
                },
            ),
            (
                "mgba".into(),
                CoreInstall {
                    path: irori_mgba.clone(),
                    date: "2026-10-01".into(),
                    size: 20,
                },
            ),
        ];
        let installs = vec![Installation {
            engine: "retroarch".into(),
            origin: Origin::Custom,
            version: None,
            program: tmp.path().join("retroarch.exe"),
            flatpak: None,
            dir: None,
            size: 0,
        }];
        let merged = with_own_cores(&irori_cores, &installs, Some("custom"));
        let status = EngineStatus {
            manifest: irori_engines::engine("retroarch").unwrap(),
            installations: installs,
            default: Some("custom".into()),
            cores: merged,
            managed_flatpak: None,
        };
        assert!(status.has_core("swanstation"));
        assert!(status.has_core("mgba"));
        assert!(!status.core_removable("swanstation"));
        assert!(status.core_removable("mgba"));
        let (_, swan_rec) = status
            .cores
            .iter()
            .find(|(id, _)| id == "swanstation")
            .unwrap();
        assert_eq!(swan_rec.path, own_swan);
        assert_eq!(swan_rec.size, 0);
    }
}
