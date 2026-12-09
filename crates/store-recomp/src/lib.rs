//! PC recompilations store backend (`Runner::Recomp`).
//!
//! * Catalog: lazy disk-cached PC catalog from RecompLauncher (`ETag` /
//!   `If-Modified-Since`, 1-hour TTL), never fetched at startup.
//! * Library: `Store::games()` returns only installed ports so the Library stays
//!   fast and uncluttered; `Store::game(id)` resolves both installed ports and
//!   catalog entries so `Backend::game(&id)` and `InstallSheet` work seamlessly.
//! * Installs & updates: download official developer GitHub releases through
//!   `irori_core::github_releases` and `irori_depot` with SHA-256 verification,
//!   safe unpacking via `archive_guard`, automatic ROM matching across
//!   `iroriRomFolders` and `iroriRecompSources`, and safe uninstall preserving
//!   saves, mods, textures, and configs by default.

pub mod byod;
pub mod catalog;
pub mod extract;
mod install;
pub mod launch;
pub mod metadata;
mod offline;
pub mod records;
pub mod rom_index;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::github_releases::CheckKind;
use irori_core::{
    Event, EventBus, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, RemoveArgs, Runner,
    SettingsFn, Store, UpdateRequest, UserInfo, json_store,
};
use irori_recomp_api::{Catalog, CatalogEntry, Os};
use parking_lot::RwLock;

pub use byod::{RecompFilesMissing, RomCandidate};
pub use launch::RecompExecutableMissing;
pub use records::{ByodState, InstalledRecord, Layout, LinkKind, ReleaseManifest};

/// Heroic has no Recomp store, so there is nothing to import.
pub fn import_from_heroic(_heroic_config_dir: &Path) -> Result<()> {
    Ok(())
}

/// Summary of a port's BYOD, first-run, and catalog status for UI views.
#[derive(Debug, Clone)]
pub struct RecompStatus {
    pub app_name: String,
    pub title: String,
    pub game_name: Option<String>,
    pub origin: Option<String>,
    pub port_author: Option<String>,
    pub license: Option<String>,
    pub series: Option<String>,
    pub stars: Option<u64>,
    pub downloads: Option<u64>,
    pub repo_url: Option<String>,
    pub igdb_score: Option<(u8, Option<String>)>,
    pub steam_deck_supported: bool,
    pub handheld_reports: Option<u64>,
    pub install_path: String,
    pub file_mode: irori_recomp_api::FileMode,
    pub accepts: Option<String>,
    pub requirement: Option<String>,
    pub player_note: Option<String>,
    pub byod: ByodState,
    pub first_run_shown: bool,
    pub uses_wine: bool,
    pub has_executable: bool,
}

#[derive(Default)]
struct State {
    catalog: Option<Arc<Catalog>>,
    installed: records::InstalledMap,
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
}

impl State {
    fn recompose(&mut self) {
        let mut games = Vec::with_capacity(self.installed.len());
        let mut by_app = HashMap::with_capacity(self.installed.len());
        for (app, record) in &self.installed {
            let entry = self.catalog.as_ref().and_then(|c| c.find(app));
            let info = Arc::new(record.to_game_info(app, entry));
            by_app.insert(app.clone(), info.clone());
            games.push(info);
        }
        self.games = games;
        self.by_app = by_app;
    }
}

pub struct RecompStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    auto_discover_roms: bool,
    state: RwLock<State>,
}

impl RecompStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        Arc::new(Self {
            bus,
            settings,
            layout: Layout::default_paths(),
            auto_discover_roms: true,
            state: RwLock::new(State::default()),
        })
    }

    /// Construct with explicit paths and optional test endpoints (zero `$HOME`
    /// or real-network access).
    pub fn with_layout(bus: EventBus, settings: SettingsFn, layout: Layout) -> Arc<Self> {
        Arc::new(Self {
            bus,
            settings,
            layout,
            auto_discover_roms: false,
            state: RwLock::new(State::default()),
        })
    }

    pub(crate) async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T> {
        tokio::task::spawn_blocking(f)
            .await
            .context("background Recomp task failed")
    }

    pub fn record(&self, app: &str) -> Option<InstalledRecord> {
        self.state.read().installed.get(app).cloned()
    }

    /// Currently loaded catalog in memory (`None` at idle startup when no
    /// recomp ports are installed, or after `clear_catalog_cache`, until the
    /// user opens the Recomp tab or resolves an entry).
    pub fn catalog_snapshot(&self) -> Option<Arc<Catalog>> {
        self.state.read().catalog.clone()
    }

    /// Release the in-memory storefront catalog while keeping installed ports
    /// and their composed library entries intact.
    pub fn clear_catalog_cache(&self) {
        self.state.write().catalog = None;
    }

    /// Fetch or refresh the catalog on demand (called lazily when the user opens
    /// `Stores -> Recomp` or clicks Reload).
    pub async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let configured = (self.settings)().recomps_catalog_url.clone();
        let url = catalog::catalog_url(&self.layout, &configured);
        let cat = catalog::fetch_or_cached(&self.layout, &url, force).await?;
        {
            let mut s = self.state.write();
            s.catalog = Some(cat.clone());
            s.recompose();
        }
        if !self.state.read().installed.is_empty() {
            self.bus.emit(Event::LibraryChanged(Runner::Recomp));
        }
        Ok(cat)
    }

    pub(crate) async fn resolve_entry(&self, app: &str) -> Result<CatalogEntry> {
        if let Some(found) = self
            .state
            .read()
            .catalog
            .as_ref()
            .and_then(|c| c.find(app).cloned())
        {
            return Ok(found);
        }
        // Fallback: try refreshing catalog once, or synthesize from installed record.
        if let Ok(cat) = self.refresh_catalog(false).await
            && let Some(found) = cat.find(app).cloned()
        {
            return Ok(found);
        }
        if let Some(rec) = self.record(app) {
            return Ok(CatalogEntry {
                id: app.to_string(),
                name: rec.title,
                origin: rec.origin,
                repo: rec.repo,
                version: Some(rec.version),
                tag: Some(rec.tag),
                needs: rec.needs,
                cover: rec.art_cover,
                hero: rec.art_background,
                logo: rec.art_logo,
                boot: rec.boot,
                ..Default::default()
            });
        }
        bail!("{app} was not found in the Recomp catalog")
    }

    /// Status summary for BYOD setup, first-run UI prompts, and Game Page enrichment.
    pub fn recomp_status(&self, app: &str) -> Option<RecompStatus> {
        let state = self.state.read();
        let rec = state.installed.get(app)?.clone();
        let entry = state.catalog.as_ref().and_then(|c| c.find(app)).cloned();
        drop(state);

        let igdb_score = entry.as_ref().and_then(|e| {
            let score = metadata::entry_rating(e)?;
            let url = e.about.as_ref().and_then(|a| metadata::clean_opt(&a.url));
            Some((score, url))
        });
        let steam_deck_supported = entry
            .as_ref()
            .is_some_and(CatalogEntry::supports_steam_deck);
        let handheld_reports = entry
            .as_ref()
            .and_then(|e| e.handheld.as_ref())
            .filter(|h| h.ok)
            .and_then(|h| h.reports)
            .filter(|&n| n > 0);
        let port_author = entry.as_ref().and_then(|e| metadata::clean_opt(&e.author));
        let license = entry.as_ref().and_then(|e| metadata::clean_opt(&e.license));
        let series = entry
            .as_ref()
            .and_then(|e| e.about.as_ref())
            .and_then(|a| metadata::clean_opt(&a.series));
        let game_name = entry.as_ref().and_then(|e| metadata::clean_opt(&e.game));
        let repo_url = entry
            .as_ref()
            .and_then(CatalogEntry::repo_url)
            .or_else(|| rec.store_url.clone());

        Some(RecompStatus {
            app_name: app.to_string(),
            title: rec.title.clone(),
            game_name,
            origin: rec.origin.clone(),
            port_author,
            license,
            series,
            stars: entry.as_ref().and_then(|e| e.stars).filter(|&n| n > 0),
            downloads: entry.as_ref().and_then(|e| e.downloads).filter(|&n| n > 0),
            repo_url,
            igdb_score,
            steam_deck_supported,
            handheld_reports,
            install_path: rec.install_path.clone(),
            file_mode: rec.file_mode(),
            accepts: rec
                .boot
                .as_ref()
                .and_then(|b| b.files.as_ref())
                .and_then(|f| metadata::clean_opt(&f.accepts)),
            requirement: rec.requirement_text().map(str::to_owned),
            player_note: rec.player_note.clone(),
            byod: rec.byod.clone(),
            first_run_shown: rec.first_run_shown,
            uses_wine: rec.platform.needs_wine(),
            has_executable: rec.executable_path().is_some_and(|p| p.exists()),
        })
    }

    /// In-memory set of installed Recomp app ids that still need BYOD game copy
    /// setup. Performs zero filesystem I/O so UI render passes stay fast.
    pub fn pending_setup_apps(&self) -> HashSet<String> {
        self.state
            .read()
            .installed
            .iter()
            .filter(|(_, rec)| matches!(rec.byod, ByodState::Pending))
            .map(|(app, _)| app.clone())
            .collect()
    }

    /// Recorded install directory for an installed Recomp port (in-memory only).
    pub fn install_dir(&self, app: &str) -> Option<PathBuf> {
        let state = self.state.read();
        let path = state.installed.get(app)?.install_path.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Scan `iroriRomFolders`, `iroriRecompSources`, and (in production)
    /// auto-discovered multi-disk ROM folders for candidates matching `app`.
    pub async fn suggest_roms(&self, app: &str) -> Vec<RomCandidate> {
        let Some(rec) = self.record(app) else {
            return Vec::new();
        };
        let settings = (self.settings)();
        let auto_discover = self.auto_discover_roms;
        Self::blocking(move || {
            let extra = if auto_discover {
                rom_index::discover_rom_roots()
            } else {
                Vec::new()
            };
            byod::find_rom_candidates_with_extras(
                &settings,
                &extra,
                rec.origin.as_deref(),
                &rec.title,
            )
        })
        .await
        .unwrap_or_default()
    }

    /// Discover non-empty ROM folders across home and mounted drives that are
    /// not yet added to `iroriRomFolders` or `iroriRecompSources`.
    pub async fn discover_unlinked_rom_folders(&self) -> Vec<PathBuf> {
        if !self.auto_discover_roms {
            return Vec::new();
        }
        let settings = (self.settings)();
        Self::blocking(move || rom_index::unlinked_discovered_roots(&settings))
            .await
            .unwrap_or_default()
    }

    /// Build a single-pass ROM index across configured and auto-discovered
    /// multi-disk ROM folders and return the subset of `queries` `(app_id, origin, title)`
    /// that already have a matching copy on disk.
    pub async fn scan_ready_apps(
        &self,
        queries: Vec<(String, Option<String>, String)>,
    ) -> HashSet<String> {
        if queries.is_empty() {
            return HashSet::new();
        }
        let settings = (self.settings)();
        let auto_discover = self.auto_discover_roms;
        Self::blocking(move || {
            let extra = if auto_discover {
                rom_index::discover_rom_roots()
            } else {
                Vec::new()
            };
            let index = rom_index::RomIndex::scan(&settings, &extra);
            queries
                .into_iter()
                .filter(|(_, origin, title)| index.has_match(origin.as_deref(), title))
                .map(|(id, _, _)| id)
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Link a user-selected file or folder (one-off per game, without altering
    /// any global ROM folder settings) into the installed port.
    pub async fn configure_byod(&self, app: &str, source: PathBuf) -> Result<ByodState> {
        let rec = self
            .record(app)
            .with_context(|| format!("{app} is not installed"))?;
        let dir = PathBuf::from(&rec.install_path);
        let prev_byod = rec.byod.clone();
        let boot = rec.boot.clone();
        let linked = Self::blocking(move || {
            byod::unlink_byod_in_install(&dir, &prev_byod);
            byod::link_byod(&dir, boot.as_ref(), &source)
        })
        .await??;
        let result = linked.clone();
        self.update_installed(|m| {
            if let Some(entry) = m.get_mut(app) {
                entry.byod = linked;
            }
        })
        .await?;
        Ok(result)
    }

    /// Mark the one-time first-run guidance popup as seen for a `self`-setup port.
    pub async fn mark_first_run_shown(&self, app: &str) -> Result<()> {
        self.update_installed(|m| {
            if let Some(entry) = m.get_mut(app) {
                entry.first_run_shown = true;
            }
        })
        .await
    }

    /// List candidate executables inside an installed port for manual fallback selection.
    pub async fn list_installed_executables(&self, app: &str) -> Vec<PathBuf> {
        let Some(rec) = self.record(app) else {
            return Vec::new();
        };
        let dir = PathBuf::from(rec.install_path);
        let plat = rec.platform;
        Self::blocking(move || extract::list_executables(&dir, plat))
            .await
            .unwrap_or_default()
    }

    /// Save a user-picked executable relative to the port's install folder.
    pub async fn set_executable(&self, app: &str, executable: String) -> Result<()> {
        self.update_installed(|m| {
            if let Some(entry) = m.get_mut(app) {
                entry.executable = executable;
            }
        })
        .await
    }

    pub(crate) async fn update_installed(
        &self,
        f: impl FnOnce(&mut records::InstalledMap),
    ) -> Result<()> {
        let snapshot = {
            let mut s = self.state.write();
            f(&mut s.installed);
            s.recompose();
            s.installed.clone()
        };
        let path = self.layout.installed_file();
        Self::blocking(move || json_store::write(&path, &snapshot)).await??;
        self.bus.emit(Event::LibraryChanged(Runner::Recomp));
        Ok(())
    }
}

pub(crate) fn os_of(platform: InstallPlatform) -> Result<Os> {
    Ok(match platform {
        InstallPlatform::Linux => Os::Linux,
        InstallPlatform::Windows => Os::Windows,
        InstallPlatform::Mac => Os::Mac,
        InstallPlatform::Browser => bail!("Recomp ports do not have browser builds"),
    })
}

#[async_trait]
impl Store for RecompStore {
    fn runner(&self) -> Runner {
        Runner::Recomp
    }

    /// Strictly disk-only initialization (zero network calls at startup).
    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (installed, cached_cat) = Self::blocking(move || {
            let installed: records::InstalledMap =
                json_store::read_or_default(&layout.installed_file());
            // Skip reading the storefront catalog when nothing is installed so
            // idle startups do not retain ~11 MiB of unused catalog data.
            let cat = if installed.is_empty() {
                None
            } else {
                catalog::load_cached(&layout).map(Arc::new)
            };
            (installed, cat)
        })
        .await?;
        {
            let mut s = self.state.write();
            s.installed = installed;
            s.catalog = cached_cat;
            s.recompose();
        }
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        None
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }

    async fn login(&self, _input: &str) -> Result<UserInfo> {
        bail!("Recomp does not require an account")
    }

    async fn logout(&self) -> Result<()> {
        Ok(())
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        // Keep Library refresh strictly offline (only installed recomps live in
        // Library; the storefront catalog refreshes lazily when opened).
        let layout = self.layout.clone();
        let installed: records::InstalledMap =
            Self::blocking(move || json_store::read_or_default(&layout.installed_file())).await?;
        {
            let mut s = self.state.write();
            s.installed = installed;
            s.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::Recomp));
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        let s = self.state.read();
        if let Some(g) = s.by_app.get(app_name) {
            return Some(g.clone());
        }
        let entry = s.catalog.as_ref()?.find(app_name)?;
        Some(Arc::new(records::catalog_game_info(entry, None)))
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let entry = self.resolve_entry(app_name).await?;
        let cached_release = if let Some((owner, repo)) = entry.github_repo() {
            let path = self.layout.release_cache_file(owner, repo);
            Self::blocking(move || {
                json_store::read::<catalog::ParsedRelease>(&path)
                    .ok()
                    .flatten()
            })
            .await
            .unwrap_or(None)
        } else {
            None
        };
        Ok(metadata::build_extra_info(&entry, cached_release.as_ref()))
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let (entry, release, asset, _) = self
            .resolve_release_for(app_name, platform, CheckKind::Manual)
            .await?;
        Ok(InstallInfo {
            app_name: app_name.to_owned(),
            title: entry.name,
            platform,
            download_size: asset.size,
            disk_size: asset.size.saturating_mul(2),
            version: Some(release.tag_name),
            is_native: !platform.needs_wine(),
            ..Default::default()
        })
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        let (installed, catalog) = {
            let s = self.state.read();
            let installed: Vec<(String, InstalledRecord)> = s
                .installed
                .iter()
                .filter(|(_, r)| !r.pinned_version && !r.tag.is_empty())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            (installed, s.catalog.clone())
        };
        let mut updatable = Vec::new();
        for (app, rec) in installed {
            if let Some(tag) = catalog
                .as_ref()
                .and_then(|c| c.find(&app))
                .and_then(|e| e.tag.as_deref())
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                if tag != rec.tag {
                    updatable.push(app);
                }
                continue;
            }
            let Some(raw_repo) = rec.repo.as_deref() else {
                continue;
            };
            let Some((owner, repo)) = raw_repo.split_once('/') else {
                continue;
            };
            match catalog::fetch_latest_release(&self.layout, owner, repo, CheckKind::Automatic)
                .await
            {
                Ok(rel) if !rel.tag_name.is_empty() && rel.tag_name != rec.tag => {
                    updatable.push(app);
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::debug!("update check for recomp {app}: {e:#}");
                }
            }
        }
        Ok(updatable)
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let folder = {
            let s = self.state.read();
            s.catalog
                .as_ref()
                .and_then(|c| c.find(app_name))
                .map(|e| e.name.as_str())
                .filter(|name| !name.trim().is_empty())
                .map(irori_core::paths::sanitize)
                .unwrap_or_else(|| irori_core::paths::sanitize(app_name))
        };
        let base = if request.path.as_os_str().is_empty() {
            irori_core::paths::expand_home(&(self.settings)().install_folder(Runner::Recomp))
        } else {
            irori_core::paths::expand_home(&request.path.to_string_lossy())
        };
        let install_dir = base.join(folder);
        if let Some(installer) = request.installer.as_deref() {
            return Box::pin(self.run_offline_install(
                app_name,
                installer,
                install_dir,
                request.platform,
                &ctx,
            ))
            .await;
        }
        Box::pin(self.run_pipeline(
            app_name,
            install_dir,
            request.platform,
            install::Mode::Install,
            &ctx,
        ))
        .await
    }

    async fn update(
        &self,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let rec = self
            .record(app_name)
            .with_context(|| format!("{app_name} is not installed"))?;
        Box::pin(self.run_pipeline(
            app_name,
            PathBuf::from(rec.install_path),
            rec.platform,
            install::Mode::Update,
            &ctx,
        ))
        .await
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        self.update(app_name, &UpdateRequest::default(), ctx).await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let rec = self
            .record(app_name)
            .with_context(|| format!("{app_name} is not installed"))?;
        if args.delete_files {
            let install_dir = PathBuf::from(&rec.install_path);
            let app_data_dir = self.layout.app_data_dir(app_name);
            let manifest: ReleaseManifest =
                json_store::read_or_default(&self.layout.manifest_file(app_name));
            let byod = rec.byod.clone();
            let settings = (self.settings)();
            let remove_user_data = args.remove_user_data;
            Self::blocking(move || {
                byod::safe_uninstall(
                    &install_dir,
                    &app_data_dir,
                    &manifest,
                    &byod,
                    &settings,
                    remove_user_data,
                )
            })
            .await??;
        }
        let _ = std::fs::remove_file(self.layout.manifest_file(app_name));
        self.update_installed(|m| {
            m.remove(app_name);
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        let entry = self.resolve_entry(app_name).await.ok();
        let install_dir = path.to_path_buf();
        let scan_dir = install_dir.clone();
        let preferred: Vec<String> = entry
            .as_ref()
            .and_then(|e| e.boot.as_ref())
            .and_then(|b| b.start.clone())
            .into_iter()
            .collect();
        let (executable, size) = Self::blocking(move || {
            let exe = extract::detect_executable(&scan_dir, platform, &preferred)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = extract::folder_size(&scan_dir);
            (exe, size)
        })
        .await?;
        let byod = match entry.as_ref().map(CatalogEntry::file_mode) {
            Some(
                irori_recomp_api::FileMode::Folder
                | irori_recomp_api::FileMode::Flag
                | irori_recomp_api::FileMode::Env
                | irori_recomp_api::FileMode::Setup,
            ) => ByodState::Pending,
            _ => ByodState::NotNeeded,
        };
        let rec = InstalledRecord {
            title: entry
                .as_ref()
                .map(|e| e.name.clone())
                .unwrap_or_else(|| app_name.to_owned()),
            origin: entry.as_ref().and_then(|e| e.origin.clone()),
            repo: entry.as_ref().and_then(|e| e.repo.clone()),
            store_url: entry.as_ref().and_then(CatalogEntry::repo_url),
            version: "imported".into(),
            platform,
            install_path: install_dir.to_string_lossy().into_owned(),
            executable,
            size,
            art_cover: entry.as_ref().and_then(|e| e.cover.clone()),
            art_background: entry.as_ref().and_then(|e| e.hero.clone()),
            art_logo: entry.as_ref().and_then(|e| e.logo.clone()),
            needs: entry.as_ref().and_then(|e| e.needs.clone()),
            player_note: entry
                .as_ref()
                .and_then(|e| e.boot.as_ref())
                .and_then(|b| b.player_note.clone()),
            boot: entry.and_then(|e| e.boot),
            byod,
            ..Default::default()
        };
        let app_key = app_name.to_owned();
        self.update_installed(|m| {
            m.insert(app_key, rec);
        })
        .await
    }

    async fn set_install_path(&self, app_name: &str, new_path: &Path) -> Result<()> {
        let path_str = new_path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(rec) = m.get_mut(app_name) {
                rec.install_path = path_str;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.update_installed(|m| {
            if let Some(rec) = m.get_mut(app_name) {
                rec.pinned_version = pinned;
            }
        })
        .await
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let rec = self
            .record(app_name)
            .with_context(|| format!("{app_name} is not installed"))?;
        let data_dir = self.layout.app_data_dir(app_name);
        launch::build_plan(app_name, &rec, &data_dir, request)
    }
}
