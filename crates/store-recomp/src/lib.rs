//! PC recompilations store backend (`Runner::Recomp`).
//!
//! * Catalog: lazy disk-cached PC catalog from RecompLauncher (`ETag` /
//!   `If-Modified-Since`, 1-hour TTL), never fetched at startup.
//! * Library: `Store::games()` returns only installed ports so the Library stays
//!   fast and uncluttered; `Store::game(id)` resolves both installed ports and
//!   catalog entries so `Backend::game(&id)` and `InstallSheet` work seamlessly.
//! * Installs & updates: download official developer GitHub releases through
//!   `irori_core_io::github_releases` and `irori_depot` with SHA-256 verification,
//!   safe unpacking via `archive_guard`, automatic ROM matching across
//!   `iroriRomFolders` and `iroriRecompSources`, and safe uninstall preserving
//!   saves, mods, textures, and configs by default.

mod achievements;
pub mod byod;
pub mod catalog;
pub mod copy_match;
mod exe_choice;
pub mod extract;
pub mod import_external;
mod install;
pub mod launch;
mod manifest_runtime;
pub mod metadata;
mod offline;
pub mod quiver_resolve;
mod reconcile;
pub mod records;
pub mod rom_index;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Achievement, AchievementSignal, Event, EventBus, ExtraInfo, GameInfo, InstallInfo,
    InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan, LoginFlow, Outcome, RemoveArgs,
    Runner, Store, UpdateRequest, UserInfo,
};
use irori_core_io::{achievement_cache::AchievementCache, github_releases::CheckKind, json_store};
use irori_recomp_api::Os;
use irori_settings_schema::{LaunchRequest, OpContext, SettingsFn};
use parking_lot::RwLock;

pub use byod::{RecompFilesMissing, RomCandidate};
pub use catalog::CatalogWarning;
pub use copy_match::{CopyScanQuery, DetectedCopy, DetectedSource, InstalledPcGame};
pub use import_external::{ExternalRecomp, ImportedExternalRecomp};
pub use irori_recomp_api::{
    BannerInfo, Catalog, CatalogEntry, CatalogSource, ExternalLaunchOptions, FileMode,
    GroupedEntry, TrendingEntry, TrendingFeed, TrendingMove,
};
pub use launch::RecompExecutableMissing;
pub use quiver_resolve::{CatalogBuildOption, build_options_for};
pub use records::{BroughtRecord, ByodState, InstalledRecord, Layout, LinkKind, ReleaseManifest};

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
pub(crate) struct State {
    pub(crate) catalog: Option<Arc<Catalog>>,
    pub(crate) trending: Option<Arc<TrendingFeed>>,
    pub(crate) warnings: Vec<CatalogWarning>,
    pub(crate) preferred_sources: HashMap<String, CatalogSource>,
    pub(crate) installed: records::InstalledMap,
    pub(crate) games: Vec<Arc<GameInfo>>,
    pub(crate) by_app: HashMap<String, Arc<GameInfo>>,
    pub(crate) pending_launch_options: BTreeMap<String, ExternalLaunchOptions>,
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
    local_achievements: AchievementCache,
    pub(crate) pending_launch_tx: tokio::sync::watch::Sender<u64>,
    pub(crate) state: RwLock<State>,
}

impl RecompStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let layout = Layout::default_paths();
        let local_achievements =
            AchievementCache::new(layout.cache.join("achievements-local.json"), u64::MAX);
        let (pending_launch_tx, _) = tokio::sync::watch::channel(0);
        Arc::new(Self {
            bus,
            settings,
            layout,
            auto_discover_roms: true,
            local_achievements,
            pending_launch_tx,
            state: RwLock::new(State::default()),
        })
    }

    /// Construct with explicit paths and optional test endpoints (zero `$HOME`
    /// or real-network access).
    pub fn with_layout(bus: EventBus, settings: SettingsFn, layout: Layout) -> Arc<Self> {
        let local_achievements =
            AchievementCache::new(layout.cache.join("achievements-local.json"), u64::MAX);
        let (pending_launch_tx, _) = tokio::sync::watch::channel(0);
        Arc::new(Self {
            bus,
            settings,
            layout,
            auto_discover_roms: false,
            local_achievements,
            pending_launch_tx,
            state: RwLock::new(State::default()),
        })
    }

    pub(crate) async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T> {
        irori_core_io::store_helpers::blocking(f).await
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

    /// Currently loaded weekly trending chart in memory, if available.
    pub fn trending_snapshot(&self) -> Option<Arc<TrendingFeed>> {
        self.state.read().trending.clone()
    }

    /// Non-fatal catalog load warnings from the latest refresh (e.g. one feed
    /// temporarily unreachable while the other loaded cleanly).
    pub fn catalog_warnings(&self) -> Vec<CatalogWarning> {
        self.state.read().warnings.clone()
    }

    /// Record a preferred catalog source for the next install/update of `app`.
    pub fn set_preferred_source(&self, app: &str, source: CatalogSource) {
        self.state
            .write()
            .preferred_sources
            .insert(app.to_owned(), source);
    }

    pub(crate) fn take_preferred_source(&self, app: &str) -> Option<CatalogSource> {
        self.state.write().preferred_sources.remove(app)
    }

    /// Release the in-memory storefront catalog while keeping installed ports
    /// and their composed library entries intact.
    pub fn clear_catalog_cache(&self) {
        let mut s = self.state.write();
        s.catalog = None;
        s.trending = None;
    }

    /// Fetch or refresh the merged RecompLauncher + Quiver catalog on demand
    /// (called lazily when the user opens `Stores -> Recomp` or clicks Reload).
    pub async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let configured = (self.settings)().recomps_catalog_url.clone();
        let rl_url = catalog::catalog_url(&self.layout, &configured);
        let t_url = catalog::trending_url(&self.layout, &configured);
        let q_url = catalog::quiver_api_url(&self.layout, &configured);
        let loaded = catalog::fetch_or_cached_merged(
            &self.layout,
            &rl_url,
            t_url.as_deref(),
            q_url.as_deref(),
            force,
        )
        .await?;
        {
            let mut s = self.state.write();
            s.catalog = Some(loaded.catalog.clone());
            s.trending = loaded.trending;
            s.warnings = loaded.warnings;
            s.recompose();
        }
        if let Err(e) = self.follow_external_updates().await {
            tracing::warn!("following external recomp updates: {e:#}");
        }
        if !self.state.read().installed.is_empty() {
            self.bus.emit(Event::LibraryChanged(Runner::Recomp));
        }
        Ok(loaded.catalog)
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
        let rec = state.installed.get(app).filter(|r| r.installed)?.clone();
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
            .filter(|(_, rec)| rec.installed && matches!(rec.byod, ByodState::Pending))
            .map(|(app, _)| app.clone())
            .collect()
    }

    /// Recorded install directory for an installed Recomp port (in-memory only).
    pub fn install_dir(&self, app: &str) -> Option<PathBuf> {
        let state = self.state.read();
        let path = state
            .installed
            .get(app)
            .filter(|r| r.installed)?
            .install_path
            .trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Link a user-selected file or folder (one-off per game, without altering
    /// any global ROM folder settings) into the installed port.
    pub async fn configure_byod(&self, app: &str, source: PathBuf) -> Result<ByodState> {
        let rec = self
            .record(app)
            .filter(|r| r.installed)
            .with_context(|| format!("{app} is not installed"))?;
        let dir = PathBuf::from(&rec.install_path);
        let prev_byod = rec.byod.clone();
        let boot = rec.boot.clone();
        let kept_external = rec.kept_by_external().is_some();
        let source_str = source.to_string_lossy().into_owned();
        let (linked, eff_boot, primary_id) = Self::blocking(move || -> Result<_> {
            let manifest = manifest_runtime::load_manifest(&dir);
            let eff_boot = manifest_runtime::effective_boot(boot.as_ref(), manifest.as_ref());
            let primary_id = manifest_runtime::primary_input_id(manifest.as_ref());
            if !kept_external {
                byod::unlink_byod_in_install(&dir, &prev_byod);
            }
            let linked = byod::link_byod(&dir, eff_boot.as_ref(), &source)?;
            Ok((linked, eff_boot, primary_id))
        })
        .await??;
        let result = linked.clone();
        self.update_installed(|m| {
            if let Some(entry) = m.get_mut(app) {
                entry.byod = linked;
                if entry.boot.as_ref().and_then(|b| b.files.as_ref()).is_none()
                    && eff_boot.is_some()
                {
                    entry.boot = eff_boot;
                }
                entry.input_paths.insert(primary_id, source_str);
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
        let Some(rec) = self.record(app).filter(|r| r.installed) else {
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
                entry.executable_source = irori_core::ExecutableSource::UserChosen;
                entry.executable_ambiguous = false;
                entry.executable_user_chosen = true;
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
impl Store<irori_settings_schema::GameSettings> for RecompStore {
    fn runner(&self) -> Runner {
        Runner::Recomp
    }

    /// Strictly disk-only initialization (zero network calls at startup).
    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (installed, cached_cat, cached_trending, pending_launch) = Self::blocking(move || {
            let peek: records::InstalledMap = json_store::read_or_default(&layout.installed_file());
            // Skip reading the storefront catalog when nothing is installed so
            // idle startups do not retain ~11 MiB of unused catalog data.
            if peek.is_empty() {
                return (peek, None, None, Vec::new());
            }
            let cat = catalog::load_cached(&layout).map(Arc::new);
            let trending = catalog::load_cached_trending(&layout).map(Arc::new);
            let (installed, pending) = reconcile::load_and_reconcile(&layout, cat.as_deref());
            (installed, cat, trending, pending)
        })
        .await?;
        {
            let mut s = self.state.write();
            s.installed = installed;
            s.catalog = cached_cat;
            s.trending = cached_trending;
            s.recompose();
        }
        self.queue_pending_launch_options(pending_launch);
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
        let cached_cat = self.state.read().catalog.clone();
        let (installed, pending_launch) =
            Self::blocking(move || reconcile::load_and_reconcile(&layout, cached_cat.as_deref()))
                .await?;
        let should_emit = {
            let mut s = self.state.write();
            let had_installed = !s.installed.is_empty();
            s.installed = installed;
            s.recompose();
            had_installed || !s.installed.is_empty()
        };
        self.queue_pending_launch_options(pending_launch);
        if should_emit {
            self.bus.emit(Event::LibraryChanged(Runner::Recomp));
        }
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
        let preferred_source = self.state.read().preferred_sources.get(app_name).copied();
        let resolved = self
            .resolve_release_for(app_name, platform, CheckKind::Manual, preferred_source)
            .await?;
        Ok(InstallInfo {
            app_name: app_name.to_owned(),
            title: resolved.entry.name,
            platform,
            download_size: resolved.asset.size,
            disk_size: resolved.asset.size.saturating_mul(2),
            version: Some(resolved.release.tag_name),
            is_native: !platform.needs_wine(),
            ..Default::default()
        })
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        self.check_updatable_games().await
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
        let base = irori_core_io::store_helpers::resolve_install_base(
            request,
            &Runner::Recomp,
            &(self.settings)(),
        );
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
            .filter(|r| r.installed)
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
            .with_context(|| format!("{app_name} is not in the library"))?;
        // Never delete files owned by RecompLauncher or Quiver Launcher until
        // Irori has taken over ownership via an in-place update.
        if rec.installed
            && args.delete_files
            && !rec.install_path.trim().is_empty()
            && rec.kept_by_external().is_none()
        {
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
        } else if !rec.installed && args.remove_user_data {
            let app_data_dir = self.layout.app_data_dir(app_name);
            let settings = (self.settings)();
            Self::blocking(move || {
                irori_core_io::store_helpers::remove_dir_protected(&app_data_dir, &settings)
            })
            .await??;
        }
        irori_core_io::store_helpers::remove_file_quietly(&self.layout.manifest_file(app_name));
        self.update_installed(|m| {
            if args.keep_in_library {
                if let Some(entry) = m.get_mut(app_name) {
                    entry.installed = false;
                    entry.install_path.clear();
                    entry.executable.clear();
                    entry.executable_source = irori_core::ExecutableSource::Unknown;
                    entry.executable_ambiguous = false;
                    entry.executable_user_chosen = false;
                    entry.size = 0;
                    entry.byod = ByodState::NotNeeded;
                }
            } else {
                m.remove(app_name);
            }
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        self.import_folder(app_name, path, platform).await
    }

    async fn set_install_path(&self, app_name: &str, new_path: &Path) -> Result<()> {
        self.relocate_install(app_name, new_path).await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.update_installed(|m| {
            if let Some(rec) = m.get_mut(app_name) {
                rec.pinned_version = pinned;
            }
        })
        .await
    }

    fn supports_executable_picker(&self) -> bool {
        true
    }

    async fn executable_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<irori_core::ExecutableCandidate>> {
        self.ranked_candidates(app_name).await
    }

    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        self.update_executable_choice(app_name, executable).await
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let rec = self
            .record(app_name)
            .filter(|r| r.installed)
            .with_context(|| format!("{app_name} is not installed"))?;
        let data_dir = self.layout.app_data_dir(app_name);
        launch::build_plan(app_name, &rec, &data_dir, request)
    }

    async fn achievements(&self, app_name: &str, _language: &str) -> Result<Vec<Achievement>> {
        self.read_achievements(app_name).await
    }

    async fn achievement_signal(&self, app_name: &str) -> AchievementSignal {
        self.recomp_achievement_signal(app_name).await
    }

    async fn forget_achievements(&self, _app_name: &str) {}
}
