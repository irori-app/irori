//! PC recompilation and decompilation mod helpers: GameBanana game-hub
//! resolution, loader-aware file selection, and off-UI-thread modding hints.

#![forbid(unsafe_code)]

use std::path::Path;

use irori_core::{GameId, GameInfo, Runner};
use irori_mods::gamebanana::{self, GameBananaFile};
use irori_mods::layout;
use irori_mods::recomp;

pub use irori_mods::recomp::RecompLoaderKind;

use crate::Svc;

/// Modding guidance for a recognized native PC recompilation port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecompModHint {
    pub profile_id: &'static str,
    pub loader: RecompLoaderKind,
    pub mods_dir: String,
    pub needs_portable_marker: bool,
}

/// Blocking helper that resolves a recompilation game's modding hint from
/// catalog metadata and its optional install directory.
///
/// Must only be called off the GPUI UI thread (for example via
/// [`irori_services::Backend::spawn_blocking`]).
pub(crate) fn compute_recomp_mod_hint(
    app_name: &str,
    title: &str,
    install_dir: Option<&Path>,
) -> Option<RecompModHint> {
    let profile = recomp::lookup_profile(app_name, title, install_dir)?;
    let mods_dir = install_dir
        .map(layout::recomp_mods_dir)
        .unwrap_or_else(|| profile.mods_dir.to_string());
    let needs_portable_marker = profile.supports_portable_marker
        && install_dir.is_some_and(|d| !recomp::is_n64recomp_portable(d));
    Some(RecompModHint {
        profile_id: profile.id,
        loader: profile.loader,
        mods_dir,
        needs_portable_marker,
    })
}

/// Resolve the GameBanana game hub id for a PC recompilation game.
///
/// Uses the static profile's verified `gamebanana_game_id` directly with zero
/// network I/O when available; otherwise searches GameBanana with the
/// profile's `gamebanana_search_name` before falling back to `game.title`.
pub async fn resolve_recomp_gamebanana_id(game: &GameInfo, base: &str) -> Option<u64> {
    let app_name = game.app_name.clone();
    let title = game.title.clone();
    let install_dir = game.install_path();
    let profile = irori_core::task::spawn_blocking(move || {
        recomp::lookup_profile(&app_name, &title, install_dir.as_deref())
    })
    .await
    .ok()
    .flatten();

    if let Some(profile) = profile {
        if let Some(gid) = profile.gamebanana_game_id {
            return Some(gid);
        }
        if let Some(search_name) = profile.gamebanana_search_name {
            if let Some(found) = gamebanana::search_game(base, search_name)
                .await
                .ok()
                .flatten()
            {
                return Some(found.id);
            }
            if search_name.eq_ignore_ascii_case(&game.title) {
                return None;
            }
        }
    }

    gamebanana::search_game(base, &game.title)
        .await
        .ok()
        .flatten()
        .map(|g| g.id)
}

/// Resolve the GameBanana game hub id for any library game against
/// [`gamebanana::API_BASE`], using [`resolve_recomp_gamebanana_id`] for
/// `Runner::Recomp` titles.
pub(crate) async fn resolve_gb_id(runner: Runner, game: &GameInfo) -> Option<u64> {
    if runner == Runner::Recomp {
        resolve_recomp_gamebanana_id(game, gamebanana::API_BASE).await
    } else {
        gamebanana::search_game(gamebanana::API_BASE, &game.title)
            .await
            .ok()
            .flatten()
            .map(|g| g.id)
    }
}

fn file_ext(name: &str) -> Option<&str> {
    let (stem, ext) = name.trim().rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(ext)
}

fn is_archive_ext(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("zip")
        || ext.eq_ignore_ascii_case("7z")
        || ext.eq_ignore_ascii_case("rar")
}

/// Choose the best downloadable GameBanana file when no explicit `file_id` was
/// selected.
///
/// Prefers standalone packages matching `loader` (`.nrm` for
/// [`RecompLoaderKind::Nrm`], `.otr`/`.o2r` for [`RecompLoaderKind::OtrO2r`]),
/// then standard mod archives (`.zip`/`.7z`/`.rar`) over non-mod attachments
/// such as screenshots or readmes, falling back to `files.first()`.
pub fn pick_gamebanana_file(
    files: &[GameBananaFile],
    loader: Option<RecompLoaderKind>,
) -> Option<&GameBananaFile> {
    match loader {
        Some(RecompLoaderKind::Nrm) => files
            .iter()
            .find(|f| file_ext(&f.file_name).is_some_and(|e| e.eq_ignore_ascii_case("nrm")))
            .or_else(|| {
                files
                    .iter()
                    .find(|f| file_ext(&f.file_name).is_some_and(is_archive_ext))
            }),
        Some(RecompLoaderKind::OtrO2r) => files
            .iter()
            .find(|f| {
                file_ext(&f.file_name)
                    .is_some_and(|e| e.eq_ignore_ascii_case("otr") || e.eq_ignore_ascii_case("o2r"))
            })
            .or_else(|| {
                files
                    .iter()
                    .find(|f| file_ext(&f.file_name).is_some_and(is_archive_ext))
            }),
        Some(RecompLoaderKind::ModFolder) => files
            .iter()
            .find(|f| file_ext(&f.file_name).is_some_and(is_archive_ext)),
        None => files.iter().find(|f| {
            file_ext(&f.file_name).is_some_and(is_archive_ext)
                || recomp::is_standalone_package_name(f.file_name.trim())
        }),
    }
    .or_else(|| files.first())
}

/// Sanitize a GameBanana file name for staging while preserving standalone
/// package extensions (`.nrm`, `.otr`, `.o2r`) and archive extensions intact.
pub(crate) fn staged_gamebanana_filename(raw_name: &str) -> String {
    let base = raw_name.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let safe = irori_core::paths::sanitize(base);
    if safe.is_empty() || safe == "_" {
        "gamebanana.zip".to_string()
    } else {
        safe
    }
}

impl Svc<'_> {
    /// Resolve modding hints for a `Runner::Recomp` game off the UI thread.
    /// Returns `None` for non-recompilation games or unrecognized ports.
    pub async fn recomp_mod_hint(&self, id: &GameId) -> Option<RecompModHint> {
        if id.runner != Runner::Recomp {
            return None;
        }
        let game = self.game(id)?;
        let app_name = game.app_name.clone();
        let title = game.title.clone();
        let install_dir = game.install_path();
        self.spawn_blocking(move || {
            compute_recomp_mod_hint(&app_name, &title, install_dir.as_deref())
        })
        .await
        .ok()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store,
        UpdateRequest, UserInfo, async_trait,
    };
    use irori_mods::gamebanana::GameBananaFile;
    use irori_mods::{DeployMethod, ModSource};
    use irori_services::Backend;
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
    use parking_lot::Mutex;
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::TcpListener;

    use super::*;
    use crate::ModsServiceExt as _;
    use crate::mods::{InstallOutcome, new_entry};

    /// Process-lifetime `Paths` root shared across offline tests in this binary.
    fn init_test_paths() -> PathBuf {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let dir = ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("create test paths root");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });
        dir.path().to_path_buf()
    }

    struct OfflineHttpServer {
        base: String,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl OfflineHttpServer {
        async fn start(
            handler: impl Fn(&str) -> serde_json::Value + Send + Sync + 'static,
        ) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            let requests = Arc::new(Mutex::new(Vec::new()));
            let reqs = requests.clone();
            let handler = Arc::new(handler);
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let reqs = reqs.clone();
                    let handler = handler.clone();
                    tokio::spawn(async move {
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                        loop {
                            line.clear();
                            if reader.read_line(&mut line).await.unwrap_or(0) == 0
                                || line.trim().is_empty()
                            {
                                break;
                            }
                        }
                        reqs.lock().push(path.clone());
                        let body = handler(&path).to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let mut stream = reader.into_inner();
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    });
                }
            });
            Self {
                base: format!("http://{addr}"),
                requests,
            }
        }

        fn requests(&self) -> Vec<String> {
            self.requests.lock().clone()
        }
    }

    struct StubStore {
        runner: Runner,
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for StubStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    fn make_game(runner: Runner, app_name: &str, title: &str, dir: Option<&Path>) -> Arc<GameInfo> {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app_name.into(),
                title: title.into(),
                is_installed: dir.is_some(),
                is_linux_native: true,
                platforms: vec![InstallPlatform::Linux],
                install: dir.map(|d| InstalledInfo {
                    install_path: d.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Linux,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    }

    fn gb_file(id: u64, file_name: &str) -> GameBananaFile {
        GameBananaFile {
            id,
            file_name: file_name.into(),
            download_url: format!("https://gamebanana.com/dl/{id}"),
            size: 1024,
            description: None,
        }
    }

    #[tokio::test]
    async fn resolve_recomp_gamebanana_id_hits_exact_id_and_falls_back_to_search_name() {
        let server = OfflineHttpServer::start(|path| {
            if path.contains("Banjo") {
                serde_json::json!({
                    "_aRecords": [{
                        "_idRow": 30042,
                        "_sName": "Banjo: Recompiled"
                    }]
                })
            } else if path.contains("Custom+Port") || path.contains("Custom%20Port") {
                serde_json::json!({
                    "_aRecords": [{
                        "_idRow": 40099,
                        "_sName": "Custom Port"
                    }]
                })
            } else {
                serde_json::json!({ "_aRecords": [] })
            }
        })
        .await;

        // Verified profile id hits immediately with zero network requests.
        let zelda = make_game(Runner::Recomp, "zelda64recomp", "Majora's Mask", None);
        assert_eq!(
            resolve_recomp_gamebanana_id(&zelda, &server.base).await,
            Some(21763)
        );
        assert!(
            server.requests().is_empty(),
            "verified profile id must make zero network calls, got: {:?}",
            server.requests()
        );

        // Unverified profile searches GameBanana with `gamebanana_search_name` first.
        let banjo = make_game(Runner::Recomp, "banjorecomp", "My BK Copy", None);
        assert_eq!(
            resolve_recomp_gamebanana_id(&banjo, &server.base).await,
            Some(30042)
        );
        assert!(
            server.requests().iter().any(|p| p.contains("Banjo")),
            "expected search using profile search name, got: {:?}",
            server.requests()
        );

        // When profile search name returns nothing, falls back to `game.title`.
        let fallback = make_game(Runner::Recomp, "starfox64recomp", "Custom Port", None);
        assert_eq!(
            resolve_recomp_gamebanana_id(&fallback, &server.base).await,
            Some(40099)
        );
    }

    #[test]
    fn pick_gamebanana_file_prefers_loader_extension_and_falls_back_safely() {
        let nrm_files = vec![
            gb_file(1, "preview.png"),
            gb_file(2, "README.txt"),
            gb_file(3, "bundle.zip"),
            gb_file(4, "better_camera.nrm"),
        ];
        assert_eq!(
            pick_gamebanana_file(&nrm_files, Some(RecompLoaderKind::Nrm)).map(|f| f.id),
            Some(4)
        );

        // Without a bare `.nrm`, Nrm prefers archives over non-mod attachments.
        let zip_only = vec![
            gb_file(1, "screenshot.png"),
            gb_file(2, "mod_archive.zip"),
            gb_file(3, "notes.txt"),
        ];
        assert_eq!(
            pick_gamebanana_file(&zip_only, Some(RecompLoaderKind::Nrm)).map(|f| f.id),
            Some(2)
        );

        // OtrO2r prefers `.otr` / `.o2r` over `.zip` and non-mod files.
        let otr_files = vec![
            gb_file(10, "readme.txt"),
            gb_file(11, "extras.zip"),
            gb_file(12, "HD_TEXTURES.O2R"),
        ];
        assert_eq!(
            pick_gamebanana_file(&otr_files, Some(RecompLoaderKind::OtrO2r)).map(|f| f.id),
            Some(12)
        );
        let otr_first = vec![gb_file(20, "preview.jpg"), gb_file(21, "pack.otr")];
        assert_eq!(
            pick_gamebanana_file(&otr_first, Some(RecompLoaderKind::OtrO2r)).map(|f| f.id),
            Some(21)
        );

        // ModFolder prefers archives over attachments.
        let folder_files = vec![gb_file(30, "banner.png"), gb_file(31, "unleashed_hud.7z")];
        assert_eq!(
            pick_gamebanana_file(&folder_files, Some(RecompLoaderKind::ModFolder)).map(|f| f.id),
            Some(31)
        );

        // Safe fallback to first file when no mod/archive extension is present, and None on empty.
        let fallback_only = vec![gb_file(40, "instructions.txt"), gb_file(41, "cover.png")];
        assert_eq!(
            pick_gamebanana_file(&fallback_only, Some(RecompLoaderKind::Nrm)).map(|f| f.id),
            Some(40)
        );
        assert_eq!(pick_gamebanana_file(&[], Some(RecompLoaderKind::Nrm)), None);

        // Staging filename helper preserves `.nrm`/`.otr`/`.o2r` extensions intact.
        assert_eq!(
            staged_gamebanana_filename("better_camera.nrm"),
            "better_camera.nrm"
        );
        assert_eq!(
            staged_gamebanana_filename("nested/HD_PACK.O2R "),
            "HD_PACK.O2R"
        );
        assert_eq!(staged_gamebanana_filename("pack.otr"), "pack.otr");
        assert_eq!(staged_gamebanana_filename("   "), "gamebanana.zip");
    }

    #[tokio::test]
    async fn recomp_mod_hint_tracks_portable_marker_and_filters_non_recomp() {
        let _root = init_test_paths();
        let tmp = tempfile::tempdir().expect("tempdir");
        let zelda_dir = tmp.path().join("zelda");
        let soh_dir = tmp.path().join("soh");
        let steam_dir = tmp.path().join("steam");
        std::fs::create_dir_all(&zelda_dir).expect("mkdir zelda");
        std::fs::create_dir_all(&soh_dir).expect("mkdir soh");
        std::fs::create_dir_all(&steam_dir).expect("mkdir steam");

        let zelda = make_game(
            Runner::Recomp,
            "zelda64recomp",
            "Zelda 64: Recompiled",
            Some(&zelda_dir),
        );
        let soh = make_game(
            Runner::Recomp,
            "shipwright",
            "Ship of Harkinian",
            Some(&soh_dir),
        );
        let steam = make_game(Runner::Steam, "489830", "Skyrim", Some(&steam_dir));
        let (zelda_id, soh_id, steam_id) = (zelda.id(), soh.id(), steam.id());

        let backend = Backend::start_for_tests(move |_, _| {
            vec![
                Arc::new(StubStore {
                    runner: Runner::Recomp,
                    games: vec![zelda, soh],
                }) as DynStore,
                Arc::new(StubStore {
                    runner: Runner::Steam,
                    games: vec![steam],
                }) as DynStore,
            ]
        })
        .expect("start backend");
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );

        // Missing `portable.txt` -> `needs_portable_marker = true`.
        let hint_missing = backend
            .recomp_mod_hint(&zelda_id)
            .await
            .expect("zelda hint");
        assert_eq!(
            hint_missing,
            RecompModHint {
                profile_id: "zelda64recomp",
                loader: RecompLoaderKind::Nrm,
                mods_dir: "mods".into(),
                needs_portable_marker: true,
            }
        );

        // Creating `portable.txt` clears `needs_portable_marker`.
        std::fs::write(zelda_dir.join("portable.txt"), b"").expect("write portable.txt");
        let hint_present = backend
            .recomp_mod_hint(&zelda_id)
            .await
            .expect("zelda hint after portable.txt");
        assert!(!hint_present.needs_portable_marker);

        // Ship of Harkinian does not need `portable.txt`.
        let soh_hint = backend.recomp_mod_hint(&soh_id).await.expect("soh hint");
        assert_eq!(soh_hint.profile_id, "shipwright");
        assert_eq!(soh_hint.loader, RecompLoaderKind::OtrO2r);
        assert!(!soh_hint.needs_portable_marker);

        // Non-Recomp games return None.
        assert_eq!(backend.recomp_mod_hint(&steam_id).await, None);
    }

    #[tokio::test]
    async fn nrm_package_with_zip_magic_deploys_intact_and_restores_cleanly() {
        let _root = init_test_paths();
        let tmp = tempfile::tempdir().expect("tempdir");
        let game_dir = tmp.path().join("zelda_game");
        std::fs::create_dir_all(&game_dir).expect("mkdir game_dir");
        std::fs::write(game_dir.join("Zelda64Recompiled"), b"stub-bin").expect("write bin");

        // Payload starts with ZIP local file header magic `PK\x03\x04` and must stay intact.
        let nrm_payload = b"PK\x03\x04\x14\x00\x00\x00recomp-nrm-package-bytes".to_vec();
        let src_nrm = tmp.path().join("cool_recomp_mod.nrm");
        std::fs::write(&src_nrm, &nrm_payload).expect("write .nrm");

        let game = make_game(
            Runner::Recomp,
            "zelda64recomp-e2e-nrm",
            "Zelda 64: Recompiled",
            Some(&game_dir),
        );
        let game_id = game.id();
        let store_game = game.clone();
        let backend = Backend::start_for_tests(move |_, _| {
            vec![Arc::new(StubStore {
                runner: Runner::Recomp,
                games: vec![store_game],
            }) as DynStore]
        })
        .expect("start backend");
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );

        let entry = new_entry(
            "Cool Recomp Mod".into(),
            Some("1.0.0".into()),
            ModSource::Archive {
                file_name: "cool_recomp_mod.nrm".into(),
            },
        );
        let outcome = Svc(&backend)
            .install_from_file(&game_id, &src_nrm, entry, None)
            .await
            .expect("install .nrm");
        assert!(matches!(outcome, InstallOutcome::Installed { .. }));

        // Pin deterministic hardlink deployment (no FUSE mount required in headless sandboxes).
        backend
            .set_mod_method(&game_id, DeployMethod::Hardlinks)
            .await
            .expect("set deploy method");

        let log = tmp.path().join("launch.log");
        let applied = Svc(&backend)
            .apply_mods(&game_id, &game, &log)
            .await
            .expect("apply mods");
        assert!(applied, "expected .nrm mod to be applied");

        let deployed_nrm = game_dir.join("mods").join("cool_recomp_mod.nrm");
        assert!(
            deployed_nrm.is_file(),
            "expected intact .nrm at {}",
            deployed_nrm.display()
        );
        assert_eq!(
            std::fs::read(&deployed_nrm).expect("read deployed .nrm"),
            nrm_payload
        );
        // Verify nothing was unzipped beside it.
        let mods_entries: Vec<String> = std::fs::read_dir(game_dir.join("mods"))
            .expect("read mods dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(mods_entries, vec!["cool_recomp_mod.nrm"]);

        Svc(&backend).restore_mods(&game_id, &game.title).await;
        assert!(
            !deployed_nrm.exists(),
            "deployed .nrm should be removed on restore"
        );
    }
}
