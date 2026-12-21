//! `RecompPort` implementation backed by `irori_recomp::RecompStore`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_recomp::{RecompExecutableMissing, RecompFilesMissing, RecompStore};
use irori_ui::store_ports::recomp::{
    AboutInfo, ByodState, Catalog, CatalogEntry, CopyScanQuery, DetectedCopy, DetectedSource,
    FileMode, GroupedEntry, HandheldInfo, InstalledPcGame, Origin, RecompLaunchError, RecompPort,
    RecompStatus, RomCandidate,
};

struct RecompPortImpl(Arc<RecompStore>);

pub(super) fn new(store: Arc<RecompStore>) -> Arc<dyn RecompPort> {
    Arc::new(RecompPortImpl(store))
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
    })
}

fn from_group(g: irori_recomp::GroupedEntry) -> GroupedEntry {
    GroupedEntry {
        primary: from_entry(&g.primary),
        group_name: g.group_name,
        why: g.why,
        alternatives: g.alternatives.iter().map(|a| from_entry(a)).collect(),
    }
}

fn from_catalog(cat: &irori_recomp::Catalog) -> Arc<Catalog> {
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
    })
}

fn to_pc_game(g: InstalledPcGame) -> irori_recomp::InstalledPcGame {
    irori_recomp::InstalledPcGame {
        runner: g.runner,
        title: g.title,
        alt_titles: g.alt_titles,
        install_path: g.install_path,
    }
}

#[irori_core::async_trait]
impl RecompPort for RecompPortImpl {
    fn catalog_snapshot(&self) -> Option<Arc<Catalog>> {
        self.0.catalog_snapshot().map(|c| from_catalog(&c))
    }

    fn clear_catalog_cache(&self) {
        self.0.clear_catalog_cache();
    }

    async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>> {
        let cat = self.0.refresh_catalog(force).await?;
        Ok(from_catalog(&cat))
    }

    fn recomp_status(&self, app: &str) -> Option<RecompStatus> {
        let s = self.0.recomp_status(app)?;
        Some(RecompStatus {
            app_name: s.app_name,
            title: s.title,
            game_name: s.game_name,
            origin: s.origin,
            port_author: s.port_author,
            license: s.license,
            series: s.series,
            stars: s.stars,
            downloads: s.downloads,
            repo_url: s.repo_url,
            igdb_score: s.igdb_score,
            steam_deck_supported: s.steam_deck_supported,
            handheld_reports: s.handheld_reports,
            install_path: s.install_path,
            file_mode: from_file_mode(s.file_mode),
            accepts: s.accepts,
            requirement: s.requirement,
            player_note: s.player_note,
            byod: from_byod_state(s.byod),
            first_run_shown: s.first_run_shown,
            uses_wine: s.uses_wine,
            has_executable: s.has_executable,
        })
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
            .map(|c| RomCandidate {
                path: c.path,
                label: c.label,
                from_emulation: c.from_emulation,
                exact_match: c.exact_match,
            })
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
            .map(|q| irori_recomp::CopyScanQuery {
                id: q.id,
                origin: q.origin,
                title: q.title,
                game: q.game,
            })
            .collect();
        let pcs = pc_games.into_iter().map(to_pc_game).collect();
        self.0
            .scan_detected_copies(qs, pcs)
            .await
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    DetectedCopy {
                        source: match v.source {
                            irori_recomp::DetectedSource::RomFile(ext) => {
                                DetectedSource::RomFile(ext)
                            }
                            irori_recomp::DetectedSource::RomDump => DetectedSource::RomDump,
                            irori_recomp::DetectedSource::StoreInstall(r) => {
                                DetectedSource::StoreInstall(r)
                            }
                        },
                        path: v.path,
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{AppSettings, EventBus, Runner};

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
        let dto = from_catalog(&raw_cat);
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
            catalog_url: None,
            github_api_base: None,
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
                    catalog_url: None,
                    github_api_base: None,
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
