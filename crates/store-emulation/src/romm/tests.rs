use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use irori_core::{
    EventBus, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchEnvironment, Outcome,
    RemoveArgs, Runner, SessionExpired, Store as _,
};
use irori_engines::systems;
use irori_romm_api::{Platform, RommError};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};
use irori_test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::*;
use crate::EmulationStore;

const TEST_TOKEN: &str = "rmm_test_secret_token_987654321";

fn make_store(dir: &Path, settings: Arc<RwLock<AppSettings>>) -> Arc<EmulationStore> {
    EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || Arc::new(settings.read().clone())),
        dir.join("config"),
        dir.join("cache"),
    )
}

fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        for (name, bytes) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn png_1x1() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89,
    ]
}

fn bin_resp(content_type: &str, body: Vec<u8>) -> Resp {
    Resp {
        status: 200,
        body,
        headers: vec![("Content-Type".into(), content_type.into())],
        ..Default::default()
    }
}

fn check_auth(req: &irori_test_server::Req) -> bool {
    req.header("authorization") == Some(&format!("Bearer {TEST_TOKEN}"))
}

#[test]
fn maps_all_67_systems_and_common_romm_igdb_slugs() {
    let all_systems = systems::all();
    assert_eq!(all_systems.len(), 67);

    // Every single system in `systems.json` must map cleanly from its own id
    // (and from its libretro name when present, except `win3x` which shares
    // `"DOS"` with `dos` and disambiguates by slug).
    for sys in all_systems {
        let by_id = Platform {
            id: 1,
            slug: sys.id.clone(),
            name: sys.name.clone(),
            ..Default::default()
        };
        assert_eq!(
            map_platform(&by_id).as_deref(),
            Some(sys.id.as_str()),
            "system {} did not map from slug",
            sys.id
        );

        if !sys.libretro.is_empty() && sys.id != "win3x" {
            let by_lr = Platform {
                id: 2,
                slug: "custom-slug".into(),
                libretro_slug: Some(sys.libretro.clone()),
                ..Default::default()
            };
            assert_eq!(
                map_platform(&by_lr).as_deref(),
                Some(sys.id.as_str()),
                "system {} did not map from libretro '{}'",
                sys.id,
                sys.libretro
            );
        }
    }

    // Representative RomM / IGDB / ScreenScraper aliases.
    let cases = [
        ("sfam", "snes"),
        ("snes--1", "snes"),
        ("famicom", "nes"),
        ("ngc", "gamecube"),
        ("smd", "genesis"),
        ("genesis-slash-megadrive", "genesis"),
        ("ps", "psx"),
        ("ps1", "psx"),
        ("ps4--1", "ps4"),
        ("tg16", "pce"),
        ("turbografx16--1", "pce"),
        ("pce-cd", "pcecd"),
        ("sega-cd", "segacd"),
        ("sega32", "32x"),
        ("nintendo-switch", "switch"),
        ("nintendo-ds", "nds"),
        ("nintendo-3ds", "3ds"),
        ("neo-geo-cd", "neogeocd"),
        ("pc-dos", "dos"),
        ("windows-3.x", "win3x"),
        ("zxs", "zxspectrum"),
        ("acpc", "amstradcpc"),
        ("dc", "dreamcast"),
        ("atomiswave", "naomi"),
        ("pc-fx", "pcfx"),
        ("intv", "intellivision"),
        ("videopac", "odyssey2"),
        ("pokemon-mini", "pokemini"),
        ("atari-8-bit", "atari800"),
        ("commodore-amiga", "amiga"),
        ("commodore-64", "c64"),
        ("atari-st", "atarist"),
    ];
    for (slug, expected) in cases {
        let p = Platform {
            id: 99,
            slug: slug.into(),
            igdb_slug: Some(slug.into()),
            ..Default::default()
        };
        assert_eq!(
            map_platform(&p).as_deref(),
            Some(expected),
            "slug '{slug}' should map to '{expected}'"
        );
    }

    let unknown = Platform {
        id: 500,
        slug: "totally-unknown-console-xyz".into(),
        fs_slug: "totally-unknown-console-xyz".into(),
        name: "Totally Unknown Console".into(),
        ..Default::default()
    };
    assert_eq!(map_platform(&unknown), None);
}

#[tokio::test]
async fn connect_seals_credentials_preserves_typed_errors_and_never_leaks_token() {
    let dir = crate::tests::test_dir("romm-connect");
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let server = TestServer::start(|req| {
        if req.path == "/api/users/me" {
            if req.header("authorization") == Some("Bearer forbidden_tok") {
                return Resp::status(403);
            }
            if !check_auth(req) {
                return Resp::status(401);
            }
            return Resp::json(json!({"id": 1, "username": "retrofan"}));
        }
        if req.path == "/api/platforms" {
            if !check_auth(req) {
                return Resp::status(401);
            }
            return Resp::json(json!([
                {"id": 10, "slug": "sfam", "fs_slug": "snes", "name": "Super Nintendo", "rom_count": 3},
                {"id": 11, "slug": "n64", "fs_slug": "n64", "name": "Nintendo 64", "rom_count": 0},
                {"id": 12, "slug": "unknown-box", "fs_slug": "unknown", "name": "Mystery", "rom_count": 5}
            ]));
        }
        Resp::status(404)
    });

    let store = make_store(&dir, settings.clone());
    store.init().await.unwrap();

    // Typed error: InsecureRemoteUrl on plain HTTP public domain.
    let err = store
        .connect_romm(RommConnectInput {
            server_url: "http://romm.example.com".into(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<RommError>(),
        Some(RommError::InsecureRemoteUrl)
    ));

    // Typed error: Unauthorized on wrong token.
    let err = store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: "wrong_token".into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<RommError>(),
        Some(RommError::Unauthorized)
    ));

    // Typed error: Forbidden on 403.
    let err = store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: "forbidden_tok".into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<RommError>(),
        Some(RommError::Forbidden)
    ));

    // Successful connect.
    let input = RommConnectInput {
        server_url: server.base(),
        api_token: TEST_TOKEN.into(),
        pinned_cert_sha256: None,
        allow_insecure_remote: false,
    };
    assert!(!format!("{input:?}").contains(TEST_TOKEN));

    let snap = store.connect_romm(input).await.unwrap();
    assert!(snap.connected);
    assert_eq!(snap.username, "retrofan");
    assert_eq!(snap.platforms.len(), 3);
    assert!(store.romm_is_connected());

    let snes = snap.platforms.iter().find(|p| p.platform_id == 10).unwrap();
    assert_eq!(snes.system_id.as_deref(), Some("snes"));
    assert!(
        snes.enabled,
        "mapped platform with rom_count > 0 enabled by default"
    );

    let n64 = snap.platforms.iter().find(|p| p.platform_id == 11).unwrap();
    assert_eq!(n64.system_id.as_deref(), Some("n64"));
    assert!(!n64.enabled, "empty platform disabled by default");

    let mystery = snap.platforms.iter().find(|p| p.platform_id == 12).unwrap();
    assert_eq!(mystery.system_id, None);
    assert!(!mystery.enabled, "unmapped platform disabled by default");

    // Verify romm-auth.json exists and romm.json NEVER contains api_token.
    let auth_path = dir.join("config/romm-auth.json");
    let catalog_path = dir.join("config/romm.json");
    assert!(auth_path.is_file());
    assert!(catalog_path.is_file());
    let catalog_text = std::fs::read_to_string(&catalog_path).unwrap();
    assert!(
        !catalog_text.contains(TEST_TOKEN),
        "api_token must never appear in romm.json"
    );
}

#[tokio::test]
async fn sync_fetches_roms_covers_respects_exclusions_and_zero_network_init_refresh() {
    let dir = crate::tests::test_dir("romm-sync");
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let png = png_1x1();
    let cover_calls = Arc::new(AtomicUsize::new(0));
    let cover_calls_srv = cover_calls.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "sfam", "fs_slug": "snes", "name": "SNES", "rom_count": 2},
                {"id": 2, "slug": "gba", "fs_slug": "gba", "name": "GBA", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [
                    {
                        "id": 101,
                        "platform_id": 1,
                        "platform_slug": "sfam",
                        "platform_display_name": "Super Nintendo",
                        "name": "Chrono Trigger",
                        "fs_name": "Chrono Trigger (USA).sfc",
                        "fs_name_no_ext": "Chrono Trigger (USA)",
                        "fs_extension": "sfc",
                        "fs_size_bytes": 4096,
                        "summary": "Time-traveling RPG",
                        "path_cover_large": "/assets/covers/101.png",
                        "metadatum": {
                            "genres": ["Role-playing (RPG)"],
                            "companies": ["Square"],
                            "first_release_date": 794880000
                        }
                    },
                    {
                        "id": 102,
                        "platform_id": 1,
                        "platform_slug": "sfam",
                        "name": "Super Metroid",
                        "fs_name": "Super Metroid (USA).sfc",
                        "fs_name_no_ext": "Super Metroid (USA)",
                        "fs_extension": "sfc",
                        "fs_size_bytes": 2048
                    }
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            p if p.starts_with("/api/roms?platform_id=2") => Resp::json(json!({
                "items": [
                    {
                        "id": 201,
                        "platform_id": 2,
                        "platform_slug": "gba",
                        "name": "Golden Sun",
                        "fs_name": "Golden Sun (USA).gba",
                        "fs_name_no_ext": "Golden Sun (USA)",
                        "fs_extension": "gba",
                        "fs_size_bytes": 1024
                    }
                ],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            "/assets/covers/101.png" => {
                cover_calls_srv.fetch_add(1, Ordering::Relaxed);
                bin_resp("image/png", png.clone())
            }
            _ => Resp::status(404),
        }
    });

    let store = make_store(&dir, settings.clone());
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();

    // Disable GBA before syncing.
    let mut plats = store.romm_status().platforms;
    for p in &mut plats {
        if p.platform_id == 2 {
            p.enabled = false;
        }
    }
    store.update_romm_platforms(plats).await.unwrap();

    let report = store.sync_romm().await.unwrap();
    assert_eq!(report.platforms, 1);
    assert_eq!(report.games, 2);
    assert_eq!(report.added, 2);
    assert_eq!(report.removed, 0);
    assert_eq!(cover_calls.load(Ordering::Relaxed), 1);

    let snap = store.romm_status();
    assert!(snap.last_synced_at.is_some());
    assert_eq!(snap.last_error, None);
    assert_eq!(snap.synced_games, 2);
    assert!(!snap.syncing);

    let chrono = store.game("romm:101").expect("Chrono Trigger in library");
    assert!(!chrono.is_installed);
    assert!(chrono.installable);
    assert_eq!(chrono.system.as_deref(), Some("snes"));
    assert_eq!(chrono.developer.as_deref(), Some("Square"));
    assert_eq!(chrono.release_date.as_deref(), Some("1995-03-11"));
    assert!(
        chrono
            .art_cover
            .as_deref()
            .is_some_and(|u| u.starts_with("file://") && u.ends_with("101.png")),
        "expected cached file:// cover, got {:?}",
        chrono.art_cover
    );
    assert!(!store.is_available("romm:101").await);
    assert!(
        store
            .achievements("romm:101", "en")
            .await
            .unwrap()
            .is_empty()
    );

    // Launch before install fails cleanly.
    let launch_req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.join("launch.log"),
    };
    assert!(
        store
            .launch("romm:101", &launch_req, OpContext::detached())
            .await
            .is_err()
    );

    let extra = store.extra_info("romm:101").await.unwrap();
    assert_eq!(extra.description.as_deref(), Some("Time-traveling RPG"));
    assert_eq!(extra.developers, vec!["Square"]);
    assert_eq!(extra.genres, vec!["Role-playing (RPG)"]);
    assert_eq!(extra.release_date.as_deref(), Some("1995-03-11"));

    // Remove from library (`delete_files: false`) -> excluded on next sync.
    store
        .uninstall(
            "romm:102",
            RemoveArgs {
                delete_files: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(store.game("romm:102").is_none());
    assert_eq!(store.romm_status().excluded_count, 1);

    let report2 = store.sync_romm().await.unwrap();
    assert_eq!(report2.games, 1);
    assert!(store.game("romm:102").is_none());
    // Cover for 101 was already cached on disk, so it is NOT re-fetched.
    assert_eq!(cover_calls.load(Ordering::Relaxed), 1);

    // Restore excluded IDs and re-sync.
    let restored = store.restore_romm_excluded().await.unwrap();
    assert_eq!(restored, 1);
    let report3 = store.sync_romm().await.unwrap();
    assert_eq!(report3.games, 2);
    assert!(store.game("romm:102").is_some());

    // Opt-out visibility check: turning `romm` off hides all RomM games.
    settings.write().romm = false;
    store.reload_romm_visibility();
    assert!(store.games().is_empty());
    assert!(store.entry("romm:101").is_none());

    settings.write().romm = true;
    store.set_active(true).await.unwrap();
    assert_eq!(store.games().len(), 2);

    // Zero-network startup & refresh check on a fresh store instance.
    let req_before = server.requests().len();
    let restarted = make_store(&dir, settings.clone());
    restarted.init().await.unwrap();
    assert_eq!(restarted.games().len(), 2);
    assert!(restarted.romm_is_connected());
    restarted.refresh(false).await.unwrap();
    assert_eq!(
        server.requests().len(),
        req_before,
        "init() and refresh() must never hit the RomM server"
    );
}

#[tokio::test]
async fn sync_imports_only_enabled_platforms_when_server_ignores_filter() {
    let dir = crate::tests::test_dir("romm-sync-filter");
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));

    // RomM 4.x ignores the legacy `platform_id` key; this server goes further
    // and ignores every filter, returning both platforms' games each time.
    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "sfam", "fs_slug": "snes", "name": "SNES", "rom_count": 1},
                {"id": 2, "slug": "gba", "fs_slug": "gba", "name": "GBA", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?") => Resp::json(json!({
                "items": [
                    {"id": 101, "platform_id": 1, "name": "Chrono Trigger", "fs_name": "ct.sfc"},
                    {"id": 201, "platform_id": 2, "name": "Golden Sun", "fs_name": "gs.gba"}
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            _ => Resp::status(404),
        }
    });

    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();

    let report = store.sync_romm().await.unwrap();
    assert_eq!(report.games, 2);
    assert_eq!(
        store.game("romm:201").and_then(|g| g.system.clone()),
        Some("gba".to_string()),
        "a game must keep its own platform's system"
    );

    let mut plats = store.romm_status().platforms;
    for p in &mut plats {
        p.enabled = p.platform_id == 1;
    }
    store.update_romm_platforms(plats).await.unwrap();

    let report = store.sync_romm().await.unwrap();
    assert_eq!(report.platforms, 1);
    assert_eq!(report.games, 1);
    assert_eq!(report.removed, 1);
    assert!(store.game("romm:101").is_some());
    assert!(
        store.game("romm:201").is_none(),
        "games from a disabled platform must not be imported"
    );
}

#[tokio::test]
async fn sync_surfaces_session_expired_only_on_401() {
    let dir = crate::tests::test_dir("romm-401");
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let fail_mode = Arc::new(AtomicUsize::new(0));
    let fail_srv = fail_mode.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "bob"})),
            "/api/platforms" => match fail_srv.load(Ordering::Relaxed) {
                1 => Resp::status(401),
                2 => Resp::status(403),
                3 => Resp::status(500),
                _ => Resp::json(json!([
                    {"id": 1, "slug": "nes", "fs_slug": "nes", "name": "NES", "rom_count": 1}
                ])),
            },
            _ => Resp::status(404),
        }
    });

    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();

    // 401 -> SessionExpired(Runner::Emulation)
    fail_mode.store(1, Ordering::Relaxed);
    let err = store.sync_romm().await.unwrap_err();
    let expired = SessionExpired::of(&err).expect("401 must surface SessionExpired");
    assert_eq!(expired.runner, Runner::Emulation);
    assert!(store.romm_status().last_error.is_some());

    // 403 -> NOT SessionExpired
    fail_mode.store(2, Ordering::Relaxed);
    let err = store.sync_romm().await.unwrap_err();
    assert!(SessionExpired::of(&err).is_none());
    assert!(matches!(
        err.downcast_ref::<RommError>(),
        Some(RommError::Forbidden)
    ));

    // 500 -> NOT SessionExpired
    fail_mode.store(3, Ordering::Relaxed);
    let err = store.sync_romm().await.unwrap_err();
    assert!(SessionExpired::of(&err).is_none());
}

#[tokio::test]
async fn single_file_install_deduplicates_with_rescan_and_uninstalls_safely() {
    let dir = crate::tests::test_dir("romm-single-install");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();

    // Put an unrelated local ROM in the same folder to verify it stays visible
    // and survives RomM uninstall.
    let local_other = roms_root.join("snes/Other Local (USA).sfc");
    std::fs::create_dir_all(local_other.parent().unwrap()).unwrap();
    std::fs::write(&local_other, b"local-other-rom").unwrap();

    let payload = b"SUPER_METROID_ROM_DATA_BYTES_0123456789".to_vec();
    let payload_srv = payload.clone();
    let saw_range = Arc::new(AtomicBool::new(false));
    let saw_range_srv = saw_range.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "samus"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [{
                    "id": 50,
                    "platform_id": 1,
                    "platform_slug": "snes",
                    "name": "Super Metroid",
                    "fs_name": "Super Metroid (USA).sfc",
                    "fs_name_no_ext": "Super Metroid (USA)",
                    "fs_extension": "sfc",
                    "fs_size_bytes": payload_srv.len() as u64
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/50/content/Super%20Metroid%20%28USA%29.sfc" => {
                if let Some(range) = req.header("range")
                    && let Some(start_str) = range
                        .strip_prefix("bytes=")
                        .and_then(|r| r.strip_suffix('-'))
                    && let Ok(start) = start_str.parse::<usize>()
                    && start < payload_srv.len()
                {
                    saw_range_srv.store(true, Ordering::Relaxed);
                    let total = payload_srv.len();
                    let end = total - 1;
                    return Resp {
                        status: 206,
                        body: payload_srv[start..].to_vec(),
                        headers: vec![
                            ("Content-Type".into(), "application/octet-stream".into()),
                            (
                                "Content-Range".into(),
                                format!("bytes {start}-{end}/{total}"),
                            ),
                        ],
                        ..Default::default()
                    };
                }
                bin_resp("application/octet-stream", payload_srv.clone())
            }
            _ => Resp::status(404),
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        rom_folders: vec![roms_root.display().to_string()],
        romm_download_folder: roms_root.display().to_string(),
        ..Default::default()
    }));
    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();

    // Verify install_info.
    let info = store
        .install_info(
            "romm:50",
            InstallPlatform::Linux,
            &InstallInfoQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(info.download_size, payload.len() as u64);
    assert_eq!(info.disk_size, payload.len() as u64);
    assert!(info.is_native);

    // Seed a partial `.part` file to verify HTTP `Range` resume.
    let part_file = roms_root.join("snes/.Super Metroid (USA).sfc.part");
    std::fs::write(&part_file, &payload[..10]).unwrap();

    let progress_hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = progress_hits.clone();
    let mut ctx = OpContext::detached();
    ctx.progress = Arc::new(move |_| {
        hits_cb.fetch_add(1, Ordering::Relaxed);
    });

    // Empty `request.path` falls back to `effective_romm_download_folder()`.
    let outcome = store
        .install("romm:50", &InstallRequest::default(), ctx)
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert!(
        saw_range.load(Ordering::Relaxed),
        "should resume from .part"
    );
    assert!(progress_hits.load(Ordering::Relaxed) > 0);

    let expected_file = roms_root.join("snes/Super Metroid (USA).sfc");
    assert_eq!(std::fs::read(&expected_file).unwrap(), payload);
    assert!(!part_file.exists());
    assert!(store.is_available("romm:50").await);

    let game = store.game("romm:50").unwrap();
    assert!(game.is_installed);
    assert!(game.installable);

    // Rescan `roms_root` (which is in `iroriRomFolders`): must NOT duplicate
    // `Super Metroid`, while `Other Local` MUST appear.
    store.refresh(false).await.unwrap();
    let games = store.games();
    let metroid_cards: Vec<_> = games
        .iter()
        .filter(|g| g.title == "Super Metroid")
        .collect();
    assert_eq!(
        metroid_cards.len(),
        1,
        "installed RomM ROM must not duplicate with local folder scan: {games:?}"
    );
    assert_eq!(metroid_cards[0].app_name, "romm:50");
    assert!(games.iter().any(|g| g.title == "Other Local"));

    // Uninstall with `delete_files: true`: removes ONLY the downloaded ROM,
    // preserves the `snes` folder and `Other Local`, and keeps `romm:50`
    // reinstallable.
    store
        .uninstall(
            "romm:50",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!expected_file.exists());
    assert!(roms_root.join("snes").is_dir());
    assert!(local_other.is_file());

    let after = store.game("romm:50").expect("entry remains reinstallable");
    assert!(!after.is_installed);
    assert!(after.installable);
    assert!(!store.is_available("romm:50").await);
}

#[tokio::test]
async fn multi_file_install_zip_fallback_zip_slip_guard_and_disconnect() {
    let dir = crate::tests::test_dir("romm-multi-install");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();

    let cue1 =
        b"FILE \"Disc 1.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n".to_vec();
    let bin1 = b"DISC1_BINARY_DATA".to_vec();
    let cue2 =
        b"FILE \"Disc 2.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n".to_vec();
    let bin2 = b"DISC2_BINARY_DATA".to_vec();

    let good_zip = build_zip_bytes(&[("KEEN1.EXE", b"MZ_DOS_EXE")]);
    let evil_zip = build_zip_bytes(&[("ok.sfc", b"good"), ("../../escaped_evil.txt", b"pwned")]);

    let cue1_s = cue1.clone();
    let bin1_s = bin1.clone();
    let cue2_s = cue2.clone();
    let bin2_s = bin2.clone();
    let good_zip_s = good_zip.clone();
    let evil_zip_s = evil_zip.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "cloud"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "psx", "fs_slug": "psx", "name": "PlayStation", "rom_count": 1},
                {"id": 2, "slug": "dos", "fs_slug": "dos", "name": "MS-DOS", "rom_count": 2}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [{
                    "id": 70,
                    "platform_id": 1,
                    "platform_slug": "psx",
                    "name": "Final Fantasy VII",
                    "fs_name": "Final Fantasy VII",
                    "fs_name_no_ext": "Final Fantasy VII",
                    "fs_size_bytes": 100,
                    "multi": true
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            p if p.starts_with("/api/roms?platform_id=2") => Resp::json(json!({
                "items": [
                    {
                        "id": 71,
                        "platform_id": 2,
                        "platform_slug": "dos",
                        "name": "Commander Keen",
                        "fs_name": "Commander Keen.zip",
                        "fs_name_no_ext": "Commander Keen",
                        "fs_size_bytes": good_zip_s.len() as u64,
                        "multi": true
                    },
                    {
                        "id": 72,
                        "platform_id": 2,
                        "platform_slug": "dos",
                        "name": "Malicious Pack",
                        "fs_name": "Malicious Pack.zip",
                        "fs_name_no_ext": "Malicious Pack",
                        "fs_size_bytes": evil_zip_s.len() as u64,
                        "multi": true
                    }
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/70" => Resp::json(json!({
                "id": 70,
                "platform_id": 1,
                "platform_slug": "psx",
                "name": "Final Fantasy VII",
                "fs_name": "Final Fantasy VII",
                "multi": true,
                "files": [
                    {"id": 701, "rom_id": 70, "file_name": "Final Fantasy VII (Disc 1).cue", "file_path": "Final Fantasy VII (Disc 1).cue", "file_size_bytes": cue1_s.len() as u64},
                    {"id": 702, "rom_id": 70, "file_name": "Disc 1.bin", "file_path": "Disc 1.bin", "file_size_bytes": bin1_s.len() as u64},
                    {"id": 703, "rom_id": 70, "file_name": "Final Fantasy VII (Disc 2).cue", "file_path": "Final Fantasy VII (Disc 2).cue", "file_size_bytes": cue2_s.len() as u64},
                    {"id": 704, "rom_id": 70, "file_name": "Disc 2.bin", "file_path": "Disc 2.bin", "file_size_bytes": bin2_s.len() as u64}
                ]
            })),
            "/api/roms/701/files/content/Final%20Fantasy%20VII%20%28Disc%201%29.cue" => {
                bin_resp("application/octet-stream", cue1_s.clone())
            }
            "/api/roms/702/files/content/Disc%201.bin" => {
                bin_resp("application/octet-stream", bin1_s.clone())
            }
            "/api/roms/703/files/content/Final%20Fantasy%20VII%20%28Disc%202%29.cue" => {
                bin_resp("application/octet-stream", cue2_s.clone())
            }
            "/api/roms/704/files/content/Disc%202.bin" => {
                bin_resp("application/octet-stream", bin2_s.clone())
            }
            "/api/roms/71" => Resp::json(json!({
                "id": 71,
                "platform_id": 2,
                "platform_slug": "dos",
                "name": "Commander Keen",
                "fs_name": "Commander Keen.zip",
                "multi": true,
                "files": []
            })),
            "/api/roms/71/content/Commander%20Keen.zip" => {
                bin_resp("application/zip", good_zip_s.clone())
            }
            "/api/roms/72" => Resp::json(json!({
                "id": 72,
                "platform_id": 2,
                "platform_slug": "dos",
                "name": "Malicious Pack",
                "fs_name": "Malicious Pack.zip",
                "multi": true,
                "files": []
            })),
            "/api/roms/72/content/Malicious%20Pack.zip" => {
                bin_resp("application/zip", evil_zip_s.clone())
            }
            _ => Resp::status(404),
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        rom_folders: vec![roms_root.display().to_string()],
        ..Default::default()
    }));
    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();

    // 1. Multi-file PS1 multi-disc install -> owned_dir + .m3u playlist + 2 discs.
    let req = InstallRequest {
        path: roms_root.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let outcome = store
        .install("romm:70", &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let ff7 = store.entry("romm:70").unwrap();
    assert_eq!(ff7.discs.len(), 2);
    assert_eq!(
        ff7.path.extension().and_then(|e| e.to_str()),
        Some("m3u"),
        "multi-disc PS1 ROM should generate an .m3u playlist: {:?}",
        ff7.path
    );
    let ff7_owned = ff7.romm.as_ref().unwrap().owned_dir.clone().unwrap();
    assert!(ff7_owned.is_dir());

    // Rescan must NOT create duplicate FF7 cards even though it lives in `roms_root`.
    store.refresh(false).await.unwrap();
    assert_eq!(
        store
            .games()
            .iter()
            .filter(|g| g.title == "Final Fantasy VII")
            .count(),
        1
    );

    // 2. ZIP fallback install (DOS) -> extracts KEEN1.EXE and launches via dosbox-staging.
    let dosbox = crate::tests::test_dosbox();
    let outcome = store
        .install("romm:71", &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let keen = store.entry("romm:71").unwrap();
    assert!(keen.path.ends_with("KEEN1.EXE"));
    let plan = store
        .launch(
            "romm:71",
            &LaunchRequest {
                settings: GameSettings::default(),
                environment: LaunchEnvironment::default(),
                option: None,
                extra_args: Vec::new(),
                offline: false,
                skip_version_check: false,
                log_file: dir.join("keen.log"),
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, dosbox);

    // 3. Zip Slip attack MUST be blocked by `archive_guard`.
    let err = store
        .install("romm:72", &req, OpContext::detached())
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("unsafe path"),
        "expected archive_guard error, got: {err:#}"
    );
    assert!(!roms_root.join("escaped_evil.txt").exists());
    assert!(!dir.join("escaped_evil.txt").exists());
    assert!(!store.game("romm:72").unwrap().is_installed);

    // 4. Uninstall multi-file FF7 with `delete_files: true` removes `owned_dir`
    // while keeping the `psx` platform folder intact.
    store
        .uninstall(
            "romm:70",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!ff7_owned.exists());
    assert!(roms_root.join("psx").is_dir());
    assert!(!store.game("romm:70").unwrap().is_installed);

    // 5. Disconnect removes `romm-auth.json` and clears RomM catalog WITHOUT
    // deleting Commander Keen's downloaded files on disk.
    let keen_file = keen.path.clone();
    store.disconnect_romm().await.unwrap();
    assert!(!store.romm_is_connected());
    assert!(!dir.join("config/romm-auth.json").exists());
    assert!(
        keen_file.is_file(),
        "disconnect must not delete local ROM files"
    );
    assert!(store.game("romm:71").is_none());
}

#[tokio::test]
async fn multi_file_list_rejects_path_traversal_before_downloading() {
    let dir = crate::tests::test_dir("romm-multi-traversal");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();

    let downloads = Arc::new(AtomicUsize::new(0));
    let downloads_srv = downloads.clone();
    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "sec"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "psx", "fs_slug": "psx", "name": "PlayStation", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [{
                    "id": 99,
                    "platform_id": 1,
                    "platform_slug": "psx",
                    "name": "Traversal Test",
                    "fs_name": "Traversal Test",
                    "fs_name_no_ext": "Traversal Test",
                    "multi": true
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/99" => Resp::json(json!({
                "id": 99,
                "platform_id": 1,
                "platform_slug": "psx",
                "name": "Traversal Test",
                "fs_name": "Traversal Test",
                "multi": true,
                "files": [
                    {"id": 991, "rom_id": 99, "file_name": "evil.bin", "file_path": "../../evil.bin", "file_size_bytes": 4}
                ]
            })),
            _ => {
                downloads_srv.fetch_add(1, Ordering::Relaxed);
                bin_resp("application/octet-stream", b"evil".to_vec())
            }
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();

    let req = InstallRequest {
        path: roms_root.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let err = store
        .install("romm:99", &req, OpContext::detached())
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("unsafe path"),
        "expected archive_guard rejection, got: {err:#}"
    );
    assert_eq!(downloads.load(Ordering::Relaxed), 0);
    assert!(!roms_root.join("evil.bin").exists());
    assert!(!dir.join("evil.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_during_inflight_sync_prevents_stale_catalog_commit() {
    let dir = crate::tests::test_dir("romm-disconnect-race");
    let roms_started = Arc::new(std::sync::Barrier::new(2));
    let allow_roms_finish = Arc::new(std::sync::Barrier::new(2));
    let started_srv = roms_started.clone();
    let finish_srv = allow_roms_finish.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "racer"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => {
                started_srv.wait();
                finish_srv.wait();
                Resp::json(json!({
                    "items": [{
                        "id": 501,
                        "platform_id": 1,
                        "platform_slug": "snes",
                        "name": "Stale Game",
                        "fs_name": "Stale Game.sfc",
                        "fs_name_no_ext": "Stale Game"
                    }],
                    "total": 1,
                    "limit": 200,
                    "offset": 0
                }))
            }
            _ => Resp::status(404),
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let store = make_store(&dir, settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();

    let store_sync = store.clone();
    let sync_task = tokio::spawn(async move { store_sync.sync_romm().await });

    // Wait until `/api/roms` is actively in flight, then disconnect.
    tokio::task::spawn_blocking(move || roms_started.wait())
        .await
        .unwrap();
    store.disconnect_romm().await.unwrap();
    tokio::task::spawn_blocking(move || allow_roms_finish.wait())
        .await
        .unwrap();

    let sync_res = sync_task.await.unwrap();
    assert!(
        sync_res.is_err(),
        "stale sync must fail instead of committing after disconnect"
    );
    let snap = store.romm_status();
    assert!(!snap.connected);
    assert!(snap.platforms.is_empty());
    assert_eq!(snap.synced_games, 0);
    assert_eq!(snap.last_error, None);
    assert!(store.games().is_empty());
}

#[tokio::test]
async fn romm_sync_preserves_raw_animated_gif_and_webp_cover_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let gif_bytes = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x04\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec();
    let webp_bytes =
        b"RIFF\x18\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x00"
            .to_vec();
    let gif_srv = gif_bytes.clone();
    let webp_srv = webp_bytes.clone();

    let server = TestServer::start(move |req| {
        if !check_auth(req) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({ "id": 1, "username": "player" })),
            "/api/platforms" => Resp::json(json!([
                { "id": 1, "slug": "sfam", "fs_slug": "snes", "name": "Super Nintendo", "rom_count": 2 }
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [
                    {
                        "id": 301,
                        "platform_id": 1,
                        "platform_slug": "sfam",
                        "name": "Animated GIF Game",
                        "fs_name": "anim-gif.sfc",
                        "fs_name_no_ext": "anim-gif",
                        "fs_extension": "sfc",
                        "fs_size_bytes": 1024,
                        "path_cover_large": "/assets/covers/301.gif"
                    },
                    {
                        "id": 302,
                        "platform_id": 1,
                        "platform_slug": "sfam",
                        "name": "Animated WebP Game",
                        "fs_name": "anim-webp.sfc",
                        "fs_name_no_ext": "anim-webp",
                        "fs_extension": "sfc",
                        "fs_size_bytes": 1024,
                        "path_cover_large": "/assets/covers/302.webp"
                    }
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            "/assets/covers/301.gif" => bin_resp("image/gif", gif_srv.clone()),
            "/assets/covers/302.webp" => bin_resp("image/webp", webp_srv.clone()),
            _ => Resp::status(404),
        }
    });

    let store = make_store(dir.path(), settings);
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TEST_TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();

    let g_gif = store.game("romm:301").expect("gif game synced");
    let g_webp = store.game("romm:302").expect("webp game synced");
    let gif_url = g_gif.art_cover.as_deref().expect("gif cover");
    let webp_url = g_webp.art_cover.as_deref().expect("webp cover");
    assert!(gif_url.starts_with("file://") && gif_url.ends_with("301.gif"));
    assert!(webp_url.starts_with("file://") && webp_url.ends_with("302.webp"));
    assert_eq!(
        std::fs::read(gif_url.trim_start_matches("file://")).unwrap(),
        gif_bytes
    );
    assert_eq!(
        std::fs::read(webp_url.trim_start_matches("file://")).unwrap(),
        webp_bytes
    );
}

#[tokio::test]
async fn concurrent_update_catalog_preserves_both_entries() {
    let dir = tempfile::tempdir().unwrap();
    let state = crate::romm::state::RommState::new(dir.path(), dir.path());
    let (r1, r2) = tokio::join!(
        state.update_catalog(|c| {
            c.excluded_ids.insert(101);
        }),
        state.update_catalog(|c| {
            c.excluded_ids.insert(202);
        }),
    );
    r1.unwrap();
    r2.unwrap();
    let persisted: crate::romm::state::RommCatalogFile =
        irori_core_io::json_store::read_or_default(&dir.path().join("romm.json"));
    assert!(persisted.excluded_ids.contains(&101));
    assert!(persisted.excluded_ids.contains(&202));
}
