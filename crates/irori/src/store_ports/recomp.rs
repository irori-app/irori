//! `RecompPort` implementation backed by `irori_recomp::RecompStore`.

use std::collections::{BTreeMap, HashMap, HashSet};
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

struct RecompPortImpl(Arc<RecompStore>);

pub(super) fn new(store: Arc<RecompStore>) -> Arc<dyn RecompPort> {
    Arc::new(RecompPortImpl(store))
}

fn from_source(s: irori_recomp::CatalogSource) -> CatalogSource {
    match s {
        irori_recomp::CatalogSource::RecompLauncher => CatalogSource::RecompLauncher,
        irori_recomp::CatalogSource::Quiver => CatalogSource::Quiver,
    }
}

fn to_source(s: CatalogSource) -> irori_recomp::CatalogSource {
    match s {
        CatalogSource::RecompLauncher => irori_recomp::CatalogSource::RecompLauncher,
        CatalogSource::Quiver => irori_recomp::CatalogSource::Quiver,
    }
}

macro_rules! clone_fields {
    ($src:expr => $($dst:ident)::+ { $($f:ident),* $(,)? $(; $($extra:tt)*)? }) => {
        $($dst)::+ { $($f: $src.$f.clone(),)* $($($extra)*)? }
    };
}

macro_rules! move_fields {
    ($src:expr => $($dst:ident)::+ { $($f:ident),* $(,)? $(; $($extra:tt)*)? }) => {
        $($dst)::+ { $($f: $src.$f,)* $($($extra)*)? }
    };
}

fn from_file_mode(m: irori_recomp::FileMode) -> FileMode {
    use irori_recomp::FileMode as S;
    match m {
        S::None => FileMode::None,
        S::SelfManaged => FileMode::SelfManaged,
        S::Folder => FileMode::Folder,
        S::Flag => FileMode::Flag,
        S::Env => FileMode::Env,
        S::Setup => FileMode::Setup,
        S::Unknown => FileMode::Unknown,
    }
}

fn from_byod_state(s: irori_recomp::ByodState) -> ByodState {
    match s {
        irori_recomp::ByodState::NotNeeded => ByodState::NotNeeded,
        irori_recomp::ByodState::Pending => ByodState::Pending,
        irori_recomp::ByodState::Linked {
            source,
            relative_target,
            ..
        } => ByodState::Linked {
            source,
            relative_target,
        },
    }
}

fn from_entry(
    e: &irori_recomp::CatalogEntry,
    trending_map: &HashMap<&str, &irori_recomp::TrendingEntry>,
    banner_info: &BTreeMap<String, irori_recomp::BannerInfo>,
) -> Arc<CatalogEntry> {
    let about = e.about.as_ref().map(|a| {
        clone_fields!(a => AboutInfo { summary, developer, publisher, released, genres, modes, rating, series, url })
    });
    let handheld = e
        .handheld
        .as_ref()
        .map(|h| clone_fields!(h => HandheldInfo { ok, devices, reports }));
    let builds = irori_recomp::build_options_for(e)
        .into_iter()
        .map(|b| CatalogBuildOption {
            source: from_source(b.source),
            platform: b.platform,
            version: b.version,
            verified: b.verified,
        })
        .collect();
    let tr = trending_map.get(e.id.as_str()).copied();
    let bi = banner_info.get(&e.id);
    Arc::new(clone_fields!(e => CatalogEntry {
        id, name, game, title, origin, repo, gitlab, server, version, tag, released, size,
        downloads, players, stars, blurb, adds, description, needs, author, icon, cover, hero,
        logo, systems, assets, features, tags, license, genre, soon;
        trending_rank: tr.map(|t| t.rank),
        trending_delta: tr.and_then(irori_recomp::TrendingEntry::rank_delta),
        trending_is_new: tr.is_some_and(irori_recomp::TrendingEntry::is_new_entry),
        banner_kind: bi.and_then(|b| b.kind.clone()),
        banner_rank: bi.and_then(|b| b.rank).or_else(|| tr.map(|t| t.rank)),
        about,
        handheld,
        file_mode: from_file_mode(e.file_mode()),
        easy_setup: e.is_easy_setup(),
        requirement_text: e.requirement_text().map(str::to_owned),
        player_note: e.boot.as_ref().and_then(|b| b.player_note.clone()),
        repo_url: e.repo_url(),
        builds,
    }))
}

fn from_group(
    g: irori_recomp::GroupedEntry,
    trending_map: &HashMap<&str, &irori_recomp::TrendingEntry>,
    banner_info: &BTreeMap<String, irori_recomp::BannerInfo>,
) -> GroupedEntry {
    GroupedEntry {
        primary: from_entry(&g.primary, trending_map, banner_info),
        group_name: g.group_name,
        why: g.why,
        alternatives: g
            .alternatives
            .iter()
            .map(|a| from_entry(a, trending_map, banner_info))
            .collect(),
    }
}

fn from_catalog(
    cat: &irori_recomp::Catalog,
    trending: Option<&irori_recomp::TrendingFeed>,
    warnings: Vec<irori_recomp::CatalogWarning>,
) -> Arc<Catalog> {
    let mut trending_map: HashMap<&str, &irori_recomp::TrendingEntry> = HashMap::new();
    if let Some(feed) = trending {
        for entry in &feed.entries {
            let resolved = cat.resolve_id(entry.id.trim());
            if !resolved.is_empty() {
                trending_map.entry(resolved).or_insert(entry);
            }
        }
    }
    let banners = cat
        .banners
        .iter()
        .map(|(os, ids)| {
            (
                os.to_ascii_lowercase(),
                ids.iter()
                    .map(|id| cat.resolve_id(id.trim()).to_owned())
                    .filter(|id| !id.is_empty())
                    .collect(),
            )
        })
        .collect();
    let banner_order = cat
        .banner
        .iter()
        .map(|id| cat.resolve_id(id.trim()).to_owned())
        .filter(|id| !id.is_empty())
        .collect();
    Arc::new(Catalog {
        origins: cat
            .origins
            .iter()
            .map(|o| clone_fields!(o => Origin { id, name }))
            .collect(),
        grouped_games: cat
            .grouped_entries(false)
            .into_iter()
            .map(|g| from_group(g, &trending_map, &cat.banner_info))
            .collect(),
        coming_soon: cat
            .coming_soon_entries()
            .into_iter()
            .map(|g| from_group(g, &trending_map, &cat.banner_info))
            .collect(),
        banners,
        banner_order,
        warnings: warnings
            .into_iter()
            .map(|w| CatalogWarning {
                source: from_source(w.source),
                message: w.message,
            })
            .collect(),
    })
}

fn to_pc_game(g: InstalledPcGame) -> irori_recomp::InstalledPcGame {
    move_fields!(g => irori_recomp::InstalledPcGame { runner, title, alt_titles, install_path })
}

#[irori_core::async_trait]
impl RecompPort for RecompPortImpl {
    fn catalog_snapshot(&self) -> Option<Arc<Catalog>> {
        let trending = self.0.trending_snapshot();
        self.0
            .catalog_snapshot()
            .map(|c| from_catalog(&c, trending.as_deref(), self.0.catalog_warnings()))
    }
    fn clear_catalog_cache(&self) {
        self.0.clear_catalog_cache();
    }
    async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let catalog = self.0.refresh_catalog(force).await?;
        let trending = self.0.trending_snapshot();
        Ok(from_catalog(
            &catalog,
            trending.as_deref(),
            self.0.catalog_warnings(),
        ))
    }
    fn set_preferred_source(&self, app: &str, source: CatalogSource) {
        self.0.set_preferred_source(app, to_source(source));
    }
    fn recomp_status(&self, app: &str) -> Option<RecompStatus> {
        let s = self.0.recomp_status(app)?;
        Some(move_fields!(s => RecompStatus {
            app_name, title, game_name, origin, port_author, license, series, stars, downloads,
            repo_url, igdb_score, steam_deck_supported, handheld_reports, install_path, accepts,
            requirement, player_note, first_run_shown, uses_wine, has_executable;
            file_mode: from_file_mode(s.file_mode),
            byod: from_byod_state(s.byod),
        }))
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
    async fn configure_byod(&self, app: &str, source: PathBuf) -> Result<ByodState> {
        Ok(from_byod_state(self.0.configure_byod(app, source).await?))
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
    async fn suggest_copies(&self, app: &str, pc_games: Vec<InstalledPcGame>) -> Vec<RomCandidate> {
        let games = pc_games.into_iter().map(to_pc_game).collect();
        self.0
            .suggest_copies(app, games)
            .await
            .into_iter()
            .map(|c| move_fields!(c => RomCandidate { path, label, from_emulation, exact_match }))
            .collect()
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
            .map(|q| move_fields!(q => irori_recomp::CopyScanQuery { id, origin, title, game }))
            .collect();
        let pcs = pc_games.into_iter().map(to_pc_game).collect();
        self.0
            .scan_detected_copies(qs, pcs)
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
            .map(|e| {
                move_fields!(e => ExternalRecomp {
                    key, title, version, folder, played_secs, dismissed;
                    launcher: from_source(e.launcher),
                })
            })
            .collect()
    }
    async fn import_external_recomp(&self, key: &str) -> Result<ImportedExternalRecomp> {
        let imp = self.0.import_external_recomp(key).await?;
        Ok(move_fields!(imp => ImportedExternalRecomp {
            app_name, title, platform, prefix, played_secs, last_played, sessions;
            launch_args: imp.launch_options.args,
            launch_env: imp.launch_options.env,
            launch_wrappers: imp.launch_options.wrappers,
            use_game_mode: imp.launch_options.game_mode,
            show_mangohud: imp.launch_options.mangohud,
        }))
    }
    async fn dismiss_external_recomps(&self, keys: Vec<String>) -> Result<()> {
        self.0.dismiss_external_recomps(&keys).await
    }
}

#[cfg(test)]
#[path = "recomp_tests.rs"]
mod tests;
