//! Test adapter wrapping `RecompStore` in `irori_ui::store_ports::recomp::RecompPort`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_recomp::{RecompExecutableMissing, RecompFilesMissing, RecompStore};
use irori_ui::store_ports::recomp::{
    AboutInfo, ByodState, Catalog, CatalogBuildOption, CatalogEntry, CatalogSource, CatalogWarning,
    CopyScanQuery, DetectedCopy, DetectedSource, ExternalRecomp, FileMode, GroupedEntry,
    HandheldInfo, ImportedExternalRecomp, InstalledPcGame, Origin, RecompLaunchError, RecompPort,
    RecompStatus, RomCandidate,
};

struct TestRecomp(Arc<RecompStore>);

pub(crate) fn recomp_port(store: Arc<RecompStore>) -> Arc<dyn RecompPort> {
    Arc::new(TestRecomp(store))
}

fn from_source(s: irori_recomp::CatalogSource) -> CatalogSource {
    match s {
        irori_recomp::CatalogSource::RecompLauncher => CatalogSource::RecompLauncher,
        irori_recomp::CatalogSource::Quiver => CatalogSource::Quiver,
        irori_recomp::CatalogSource::Unbaked => CatalogSource::Unbaked,
    }
}

fn to_source(s: CatalogSource) -> irori_recomp::CatalogSource {
    match s {
        CatalogSource::RecompLauncher => irori_recomp::CatalogSource::RecompLauncher,
        CatalogSource::Quiver => irori_recomp::CatalogSource::Quiver,
        CatalogSource::Unbaked => irori_recomp::CatalogSource::Unbaked,
    }
}

fn from_file_mode(m: irori_recomp::FileMode) -> FileMode {
    match m {
        irori_recomp::FileMode::None => FileMode::None,
        irori_recomp::FileMode::SelfManaged => FileMode::SelfManaged,
        irori_recomp::FileMode::Folder => FileMode::Folder,
        irori_recomp::FileMode::Flag => FileMode::Flag,
        irori_recomp::FileMode::Env => FileMode::Env,
        irori_recomp::FileMode::Setup => FileMode::Setup,
        irori_recomp::FileMode::Unknown => FileMode::Unknown,
    }
}

pub(crate) fn recomp_entry(e: &irori_recomp::CatalogEntry) -> Arc<CatalogEntry> {
    Arc::new(CatalogEntry {
        id: e.id.clone(),
        name: e.name.clone(),
        game: e.game.clone(),
        title: e.title.clone(),
        origin: e.origin.clone(),
        repo: e.repo.clone(),
        gitlab: e.gitlab.clone(),
        server: e.server.clone(),
        version: e.version.clone(),
        tag: e.tag.clone(),
        released: e.released.clone(),
        size: e.size,
        downloads: e.downloads,
        stars: e.stars,
        blurb: e.blurb.clone(),
        adds: e.adds.clone(),
        description: e.description.clone(),
        needs: e.needs.clone(),
        author: e.author.clone(),
        icon: e.icon.clone(),
        cover: e.cover.clone(),
        hero: e.hero.clone(),
        logo: e.logo.clone(),
        systems: e.systems.clone(),
        assets: e.assets.clone(),
        features: e.features.clone(),
        tags: e.tags.clone(),
        license: e.license.clone(),
        genre: e.genre.clone(),
        soon: e.soon,
        about: e.about.as_ref().map(|a| AboutInfo {
            summary: a.summary.clone(),
            developer: a.developer.clone(),
            publisher: a.publisher.clone(),
            released: a.released.clone(),
            genres: a.genres.clone(),
            modes: a.modes.clone(),
            rating: a.rating,
            series: a.series.clone(),
            url: a.url.clone(),
        }),
        handheld: e.handheld.as_ref().map(|h| HandheldInfo {
            ok: h.ok,
            devices: h.devices.clone(),
            reports: h.reports,
        }),
        file_mode: from_file_mode(e.file_mode()),
        easy_setup: e.is_easy_setup(),
        requirement_text: e.requirement_text().map(str::to_owned),
        player_note: e.boot.as_ref().and_then(|b| b.player_note.clone()),
        repo_url: e.repo_url(),
        builds: irori_recomp::build_options_for(e)
            .into_iter()
            .map(|b| CatalogBuildOption {
                source: from_source(b.source),
                platform: b.platform,
                version: b.version,
                verified: b.verified,
            })
            .collect(),
        sources: e.effective_sources().into_iter().map(from_source).collect(),
        source_links: e
            .effective_sources()
            .into_iter()
            .filter_map(|s| e.page_url_for(s).map(|u| (from_source(s), u)))
            .collect(),
        unbaked_slug: e.unbaked.as_ref().map(|u| u.slug.clone()),
        unbaked_native_build: e.unbaked.as_ref().is_some_and(|u| u.native_build),
        archived: e.archived,
    })
}

fn from_group(g: irori_recomp::GroupedEntry) -> GroupedEntry {
    GroupedEntry {
        primary: recomp_entry(&g.primary),
        group_name: g.group_name,
        why: g.why,
        alternatives: g.alternatives.iter().map(|a| recomp_entry(a)).collect(),
    }
}

fn from_catalog(
    cat: &irori_recomp::Catalog,
    warnings: Vec<irori_recomp::CatalogWarning>,
) -> Arc<Catalog> {
    Arc::new(Catalog {
        origins: cat
            .origins
            .iter()
            .map(|o| Origin {
                id: o.id.clone(),
                name: o.name.clone(),
            })
            .collect(),
        grouped_games: cat
            .grouped_entries(false)
            .into_iter()
            .map(from_group)
            .collect(),
        coming_soon: cat
            .coming_soon_entries()
            .into_iter()
            .map(from_group)
            .collect(),
        warnings: warnings
            .into_iter()
            .map(|w| CatalogWarning {
                source: from_source(w.source),
                message: w.message,
            })
            .collect(),
    })
}

#[irori_core::async_trait]
impl RecompPort for TestRecomp {
    fn catalog_snapshot(&self) -> Option<Arc<Catalog>> {
        self.0
            .catalog_snapshot()
            .map(|c| from_catalog(&c, self.0.catalog_warnings()))
    }
    fn clear_catalog_cache(&self) {
        self.0.clear_catalog_cache();
    }
    async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let cat = self.0.refresh_catalog(force).await?;
        Ok(from_catalog(&cat, self.0.catalog_warnings()))
    }
    async fn resolve_unbaked_projects(&self, slug: &str) -> Result<Vec<CatalogEntry>> {
        let projects = self.0.resolve_unbaked_projects(slug).await?;
        Ok(projects
            .iter()
            .map(|e| Arc::unwrap_or_clone(recomp_entry(e)))
            .collect())
    }
    fn set_preferred_source(&self, app: &str, source: CatalogSource) {
        self.0.set_preferred_source(app, to_source(source));
    }
    fn recomp_status(&self, _: &str) -> Option<RecompStatus> {
        None
    }
    fn pending_setup_apps(&self) -> HashSet<String> {
        self.0.pending_setup_apps()
    }
    fn install_dir(&self, app: &str) -> Option<PathBuf> {
        self.0.install_dir(app)
    }
    fn classify_launch_error(&self, err: &anyhow::Error) -> Option<RecompLaunchError> {
        if RecompFilesMissing::of(err).is_some() {
            Some(RecompLaunchError::FilesMissing)
        } else if RecompExecutableMissing::of(err).is_some() {
            Some(RecompLaunchError::ExecutableMissing)
        } else {
            None
        }
    }
    async fn configure_byod(&self, _: &str, _: PathBuf) -> Result<ByodState> {
        Ok(ByodState::Pending)
    }
    async fn mark_first_run_shown(&self, app: &str) -> Result<()> {
        self.0.mark_first_run_shown(app).await
    }
    async fn list_installed_executables(&self, app: &str) -> Vec<PathBuf> {
        self.0.list_installed_executables(app).await
    }
    async fn set_executable(&self, app: &str, executable: String) -> Result<()> {
        self.0.set_executable(app, executable).await
    }
    async fn suggest_copies(&self, _: &str, _: Vec<InstalledPcGame>) -> Vec<RomCandidate> {
        Vec::new()
    }
    async fn discover_unlinked_rom_folders(&self) -> Vec<PathBuf> {
        self.0.discover_unlinked_rom_folders().await
    }
    async fn scan_detected_copies(
        &self,
        queries: Vec<CopyScanQuery>,
        pc_games: Vec<InstalledPcGame>,
    ) -> HashMap<String, DetectedCopy> {
        let qs = queries
            .into_iter()
            .map(|q| irori_recomp::CopyScanQuery {
                id: q.id,
                origin: q.origin,
                game: q.game,
                title: q.title,
            })
            .collect();
        let games = pc_games
            .into_iter()
            .map(|g| irori_recomp::InstalledPcGame {
                runner: g.runner,
                title: g.title,
                alt_titles: g.alt_titles,
                install_path: g.install_path,
            })
            .collect();
        self.0
            .scan_detected_copies(qs, games)
            .await
            .into_iter()
            .map(|(k, v)| {
                let source = match v.source {
                    irori_recomp::DetectedSource::RomFile(ext) => DetectedSource::RomFile(ext),
                    irori_recomp::DetectedSource::RomDump => DetectedSource::RomDump,
                    irori_recomp::DetectedSource::StoreInstall(r) => {
                        DetectedSource::StoreInstall(r)
                    }
                };
                (
                    k,
                    DetectedCopy {
                        source,
                        path: v.path,
                    },
                )
            })
            .collect()
    }
    async fn discover_external_recomps(&self) -> Vec<ExternalRecomp> {
        self.0
            .discover_external_recomps()
            .await
            .into_iter()
            .map(|e| ExternalRecomp {
                key: e.key,
                launcher: from_source(e.launcher),
                title: e.title,
                version: e.version,
                folder: e.folder,
                played_secs: e.played_secs,
                dismissed: e.dismissed,
            })
            .collect()
    }
    async fn import_external_recomp(&self, key: &str) -> Result<ImportedExternalRecomp> {
        let imp = self.0.import_external_recomp(key).await?;
        Ok(ImportedExternalRecomp {
            app_name: imp.app_name,
            title: imp.title,
            platform: imp.platform,
            prefix: imp.prefix,
            played_secs: imp.played_secs,
            last_played: imp.last_played,
            sessions: imp.sessions,
        })
    }
    async fn dismiss_external_recomps(&self, keys: Vec<String>) -> Result<()> {
        self.0.dismiss_external_recomps(&keys).await
    }
}
