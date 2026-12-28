//! `RecompPort` implementation backed by `irori_recomp::RecompStore`.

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

fn from_entry(e: &irori_recomp::CatalogEntry) -> Arc<CatalogEntry> {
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
    Arc::new(clone_fields!(e => CatalogEntry {
        id, name, game, title, origin, repo, gitlab, server, version, tag, released, size,
        downloads, stars, blurb, adds, description, needs, author, icon, cover, hero, logo,
        systems, assets, features, tags, license, genre, soon;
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

fn from_group(g: irori_recomp::GroupedEntry) -> GroupedEntry {
    GroupedEntry {
        primary: from_entry(&g.primary),
        group_name: g.group_name,
        why: g.why,
        alternatives: g.alternatives.iter().map(|a| from_entry(a)).collect(),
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
            .map(|o| clone_fields!(o => Origin { id, name }))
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

fn to_pc_game(g: InstalledPcGame) -> irori_recomp::InstalledPcGame {
    move_fields!(g => irori_recomp::InstalledPcGame { runner, title, alt_titles, install_path })
}

#[irori_core::async_trait]
impl RecompPort for RecompPortImpl {
    fn catalog_snapshot(&self) -> Option<Arc<Catalog>> {
        self.0
            .catalog_snapshot()
            .map(|c| from_catalog(&c, self.0.catalog_warnings()))
    }
    fn clear_catalog_cache(&self) {
        self.0.clear_catalog_cache();
    }
    async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let catalog = self.0.refresh_catalog(force).await?;
        Ok(from_catalog(&catalog, self.0.catalog_warnings()))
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
            app_name, title, platform, prefix, played_secs, last_played, sessions
        }))
    }
    async fn dismiss_external_recomps(&self, keys: Vec<String>) -> Result<()> {
        self.0.dismiss_external_recomps(&keys).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{EventBus, Runner};
    use irori_settings_schema::AppSettings;

    #[test]
    fn file_mode_and_byod_state_conversions_preserve_all_variants() {
        let modes = [
            (irori_recomp::FileMode::None, FileMode::None),
            (irori_recomp::FileMode::SelfManaged, FileMode::SelfManaged),
            (irori_recomp::FileMode::Folder, FileMode::Folder),
            (irori_recomp::FileMode::Flag, FileMode::Flag),
            (irori_recomp::FileMode::Env, FileMode::Env),
            (irori_recomp::FileMode::Setup, FileMode::Setup),
            (irori_recomp::FileMode::Unknown, FileMode::Unknown),
        ];
        for (src, want) in modes {
            assert_eq!(from_file_mode(src), want);
        }

        assert_eq!(
            from_byod_state(irori_recomp::ByodState::NotNeeded),
            ByodState::NotNeeded
        );
        assert_eq!(
            from_byod_state(irori_recomp::ByodState::Pending),
            ByodState::Pending
        );
        assert_eq!(
            from_byod_state(irori_recomp::ByodState::Linked {
                source: "/roms/sm64.z64".into(),
                relative_target: Some("baserom.us.z64".into()),
                link_kind: irori_recomp::LinkKind::Symlink,
            }),
            ByodState::Linked {
                source: "/roms/sm64.z64".into(),
                relative_target: Some("baserom.us.z64".into()),
            }
        );
    }

    #[test]
    fn from_catalog_preserves_entry_fields_and_grouped_sections() {
        let json = serde_json::json!({
            "origins": [{ "id": "n64", "name": "Nintendo 64" }],
            "titles": [{
                "id": "sm64",
                "name": "Super Mario 64",
                "pick": "sm64-a",
                "why": "Recommended port",
                "pc": ["sm64-a", "sm64-b"]
            }],
            "apps": [
                {
                    "id": "sm64-a",
                    "name": "SM64 Port A",
                    "game": "Super Mario 64",
                    "title": "sm64",
                    "origin": "n64",
                    "repo": "owner/sm64-a",
                    "version": "1.0.0",
                    "stars": 1234,
                    "downloads": 5678,
                    "blurb": "Native PC port",
                    "needs": "US ROM",
                    "systems": ["linux", "windows"],
                    "about": {
                        "summary": "Classic 3D platformer",
                        "developer": "Nintendo",
                        "rating": 95,
                        "genres": ["Platformer"]
                    },
                    "handheld": {
                        "ok": true,
                        "devices": ["Steam Deck"],
                        "n": 12
                    },
                    "boot": {
                        "kind": "portable",
                        "player_note": "Press F1 for menu",
                        "files": { "how": "folder", "what": "Super Mario 64 (US).z64" }
                    }
                },
                {
                    "id": "sm64-b",
                    "name": "SM64 Port B",
                    "title": "sm64",
                    "origin": "n64"
                },
                {
                    "id": "upcoming-port",
                    "name": "Upcoming Port",
                    "origin": "n64",
                    "soon": true
                }
            ]
        });
        let raw_cat: irori_recomp::Catalog = serde_json::from_value(json).unwrap();
        let dto = from_catalog(&raw_cat, Vec::new());
        assert_eq!(dto.origins.len(), 1);
        assert_eq!(dto.origins[0].id, "n64");
        assert_eq!(dto.grouped_games.len(), 1);
        assert_eq!(dto.coming_soon.len(), 1);

        let group = &dto.grouped_games[0];
        assert_eq!(group.group_name, "Super Mario 64");
        assert_eq!(group.why.as_deref(), Some("Recommended port"));
        assert_eq!(group.alternatives.len(), 1);
        assert_eq!(group.alternatives[0].id, "sm64-b");

        let primary = &group.primary;
        assert_eq!(primary.id, "sm64-a");
        assert_eq!(primary.file_mode, FileMode::Folder);
        assert!(primary.is_easy_setup());
        assert_eq!(primary.requirement_text(), Some("Super Mario 64 (US).z64"));
        assert_eq!(primary.player_note.as_deref(), Some("Press F1 for menu"));
        assert_eq!(
            primary.repo_url().as_deref(),
            Some("https://github.com/owner/sm64-a")
        );
        assert!(primary.supports_steam_deck());
        assert_eq!(primary.about.as_ref().and_then(|a| a.rating), Some(95));
        assert_eq!(primary.handheld.as_ref().and_then(|h| h.reports), Some(12));
    }

    #[tokio::test]
    async fn classify_launch_error_and_offline_store_queries() {
        let dir = tempfile::tempdir().unwrap();
        let layout = irori_recomp::Layout {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
            data: dir.path().join("data"),
            ..irori_recomp::Layout::default()
        };
        let store = RecompStore::with_layout(
            EventBus::new(),
            Arc::new(|| Arc::new(AppSettings::default())),
            layout,
        );
        let port = new(store);

        let missing_files = anyhow::Error::new(RecompFilesMissing {
            app_name: "sm64".into(),
            title: "SM64".into(),
            requirement: "ROM".into(),
        })
        .context("launching recomp");
        assert_eq!(
            port.classify_launch_error(&missing_files),
            Some(RecompLaunchError::FilesMissing)
        );

        let missing_exe = anyhow::Error::new(RecompExecutableMissing {
            app_name: "sm64".into(),
            title: "SM64".into(),
        })
        .context("launching recomp");
        assert_eq!(
            port.classify_launch_error(&missing_exe),
            Some(RecompLaunchError::ExecutableMissing)
        );

        assert_eq!(
            port.classify_launch_error(&anyhow::anyhow!("other error")),
            None
        );

        assert!(port.catalog_snapshot().is_none());
        assert!(port.recomp_status("nonexistent").is_none());
        assert!(port.pending_setup_apps().is_empty());
        assert!(port.install_dir("nonexistent").is_none());
        assert!(
            port.list_installed_executables("nonexistent")
                .await
                .is_empty()
        );

        let pc_game = InstalledPcGame {
            runner: Runner::Gog,
            title: "Doom".into(),
            alt_titles: vec!["DOOM (1993)".into()],
            install_path: dir.path().join("doom"),
        };
        let converted = to_pc_game(pc_game.clone());
        assert_eq!(converted.runner, Runner::Gog);
        assert_eq!(converted.title, "Doom");
        assert_eq!(converted.alt_titles, vec!["DOOM (1993)"]);
        assert_eq!(converted.install_path, pc_game.install_path);

        assert_eq!(
            irori_ui::store_ports::recomp::DEFAULT_CATALOG_URL,
            irori_recomp::catalog::catalog_url(
                &irori_recomp::Layout {
                    config: dir.path().join("config"),
                    cache: dir.path().join("cache"),
                    data: dir.path().join("data"),
                    ..irori_recomp::Layout::default()
                },
                ""
            )
        );
        let sample_path = std::path::Path::new("/games/mario.z64");
        for uses_wine in [false, true] {
            assert_eq!(
                irori_ui::store_ports::recomp::format_path_for_target(sample_path, uses_wine),
                irori_recomp::launch::format_path_for_target(sample_path, uses_wine)
            );
        }
    }
}
