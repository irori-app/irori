use std::io::{Cursor, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, SaveConflict, Store as _, SyncDirection,
};
use irori_settings_schema::{AppSettings, OpContext};
use irori_test_server::{Resp, TestServer};

fn bytes_resp(data: &[u8]) -> Resp {
    Resp {
        status: 200,
        body: data.to_vec(),
        ..Default::default()
    }
}
use irori_engines::cheevos::Roots;
use irori_engines::host::Os;
use irori_romm_api::md5_hex;
use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::EmulationStore;
use crate::romm::RommConnectInput;
use crate::romm::save_io::write_downloaded_save;
use irori_engines::saves::{SaveTarget, SaveTargetKind, StateFileKind};

fn test_roots(base: &Path) -> Roots {
    Roots {
        os: Os::Linux,
        home: base.join("home"),
        xdg_config: base.join("config"),
        documents: base.join("docs"),
        retroarch_home: base.join("ra-home"),
        engine_homes: base.join("engine-homes"),
    }
}

async fn setup_installed_romm_store(
    tmp: &Path,
    base_url: &str,
    sync_states: bool,
) -> (Arc<EmulationStore>, Roots) {
    let rom_dir = tmp.join("roms");
    let roots = test_roots(tmp);
    std::fs::create_dir_all(roots.retroarch_home.join("saves")).unwrap();
    std::fs::create_dir_all(roots.retroarch_home.join("states")).unwrap();
    let app = Arc::new(AppSettings {
        romm: true,
        romm_save_sync: true,
        romm_sync_states: sync_states,
        romm_download_folder: rom_dir.to_string_lossy().into_owned(),
        ..AppSettings::default()
    });
    let settings = Arc::new(move || app.clone());
    let store = EmulationStore::with_dirs(
        EventBus::new(),
        settings,
        tmp.join("store-config"),
        tmp.join("store-cache"),
    );
    store.set_save_roots(roots.clone());
    store
        .connect_romm(RommConnectInput {
            server_url: base_url.into(),
            api_token: "rmm_test_sync".into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();
    let outcome = store
        .install(
            "romm:42",
            &InstallRequest {
                path: rom_dir,
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(outcome.is_done());
    (store, roots)
}

struct RoundtripCounters {
    mode: Arc<AtomicUsize>,
    confirmed: Arc<AtomicUsize>,
    completed: Arc<AtomicUsize>,
    state_uploads: Arc<AtomicUsize>,
    state_downloads: Arc<AtomicUsize>,
}

fn start_roundtrip_server(c: &RoundtripCounters) -> TestServer {
    let mode = c.mode.clone();
    let conf = c.confirmed.clone();
    let comp = c.completed.clone();
    let st_up = c.state_uploads.clone();
    let st_dl = c.state_downloads.clone();

    TestServer::start(move |req| {
        let (path, query) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
        if let Some(resp) = common_setup_route(req.method.as_str(), path) {
            return resp;
        }
        match (req.method.as_str(), path) {
            ("POST", "/api/devices") => Resp::json(json!({
                "device_id": "dev-uuid-1",
                "name": "Irori Test"
            })),
            ("POST", "/api/sync/negotiate") => match mode.load(Ordering::SeqCst) {
                0 => Resp::json(json!({
                    "session_id": 101,
                    "operations": [{
                        "action": "download", "rom_id": 42, "save_id": 700,
                        "file_name": "../../evil.srm", "slot": "autosave",
                        "emulator": "retroarch", "reason": "server newer",
                        "server_updated_at": "2026-04-18T12:00:00Z",
                        "server_content_hash": md5_hex(b"CLOUD_V1")
                    }],
                    "total_download": 1
                })),
                1 => Resp::json(json!({
                    "session_id": 102,
                    "operations": [{
                        "action": "upload", "rom_id": 42, "save_id": null,
                        "file_name": "Super Metroid.srm", "slot": "autosave",
                        "emulator": "retroarch", "reason": "local newer"
                    }],
                    "total_upload": 1
                })),
                2 | 3 => Resp::json(json!({
                    "session_id": 103,
                    "operations": [{
                        "action": "conflict", "rom_id": 42, "save_id": 701,
                        "file_name": "Super Metroid.srm", "slot": "autosave",
                        "emulator": "retroarch", "reason": "both sides changed",
                        "server_updated_at": "2026-04-18T14:00:00Z",
                        "server_content_hash": md5_hex(b"CLOUD_V2")
                    }],
                    "total_conflict": 1
                })),
                _ => Resp::status(500),
            },
            ("GET", "/api/saves/700/content") => {
                assert!(query.contains("optimistic=false"));
                bytes_resp(b"CLOUD_V1")
            }
            ("POST", "/api/saves/700/downloaded") => {
                conf.fetch_add(1, Ordering::SeqCst);
                Resp::status(204)
            }
            ("POST", "/api/saves") => {
                if mode.load(Ordering::SeqCst) == 3 {
                    assert!(query.contains("overwrite=true"));
                }
                Resp::json(json!({
                    "id": 702, "rom_id": 42, "file_name": "Super Metroid.srm",
                    "file_size_bytes": 8, "slot": "autosave", "emulator": "retroarch",
                    "content_hash": md5_hex(b"LOCAL_V2")
                }))
            }
            ("POST", "/api/sync/sessions/101/complete")
            | ("POST", "/api/sync/sessions/102/complete")
            | ("POST", "/api/sync/sessions/103/complete") => {
                comp.fetch_add(1, Ordering::SeqCst);
                Resp::json(json!({"session": {"id": 101, "status": "completed"}}))
            }
            ("GET", "/api/states") => Resp::json(json!([
                {
                    "id": 901, "rom_id": 42, "file_name": "Super Metroid.state1",
                    "emulator": "retroarch", "core": "snes9x",
                    "content_hash": md5_hex(b"GOOD_STATE"),
                    "updated_at": "2026-04-18T12:00:00Z"
                },
                {
                    "id": 902, "rom_id": 42, "file_name": "Super Metroid.state2",
                    "emulator": "retroarch", "core": "bsnes",
                    "content_hash": md5_hex(b"WRONG_CORE_STATE"),
                    "updated_at": "2026-04-18T12:00:00Z"
                }
            ])),
            ("GET", "/api/states/901/content") => {
                st_dl.fetch_add(1, Ordering::SeqCst);
                bytes_resp(b"GOOD_STATE")
            }
            ("POST", "/api/states") => {
                st_up.fetch_add(1, Ordering::SeqCst);
                Resp::json(json!({
                    "id": 903, "rom_id": 42, "file_name": "Super Metroid.state3",
                    "emulator": "retroarch", "core": "snes9x",
                    "content_hash": md5_hex(b"LOCAL_STATE")
                }))
            }
            _ => Resp::status(404),
        }
    })
}

#[tokio::test]
async fn romm_save_sync_download_upload_conflict_and_states_roundtrip() {
    let counters = RoundtripCounters {
        mode: Arc::new(AtomicUsize::new(0)),
        confirmed: Arc::new(AtomicUsize::new(0)),
        completed: Arc::new(AtomicUsize::new(0)),
        state_uploads: Arc::new(AtomicUsize::new(0)),
        state_downloads: Arc::new(AtomicUsize::new(0)),
    };
    let server = start_roundtrip_server(&counters);

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_installed_romm_store(tmp.path(), &server.base(), true).await;

    assert!(store.supports_cloud_saves());
    let game = store.game("romm:42").unwrap();
    assert!(game.cloud_save_enabled);

    // 1. Pre-launch download writes atomically inside RetroArch saves dir and
    //    downloads only the matching-core state (skipping bsnes state 902).
    store
        .sync_saves(
            "romm:42",
            SyncDirection::Download,
            "",
            OpContext::detached(),
        )
        .await
        .unwrap();
    let expected_save = roots.retroarch_home.join("saves/Super Metroid.srm");
    assert_eq!(std::fs::read(&expected_save).unwrap(), b"CLOUD_V1");
    assert_eq!(counters.confirmed.load(Ordering::SeqCst), 1);
    assert_eq!(counters.state_downloads.load(Ordering::SeqCst), 1);
    assert!(
        roots
            .retroarch_home
            .join("states/Super Metroid.state1")
            .is_file()
    );
    assert!(
        !roots
            .retroarch_home
            .join("states/Super Metroid.state2")
            .exists(),
        "incompatible core state must not be downloaded"
    );

    // 2. Post-exit upload pushes modified save + new local state.
    std::fs::write(&expected_save, b"LOCAL_V2").unwrap();
    std::fs::write(
        roots.retroarch_home.join("states/Super Metroid.state3"),
        b"LOCAL_STATE",
    )
    .unwrap();
    counters.mode.store(1, Ordering::SeqCst);
    store
        .sync_saves("romm:42", SyncDirection::Upload, "", OpContext::detached())
        .await
        .unwrap();
    assert_eq!(counters.state_uploads.load(Ordering::SeqCst), 1);

    // 3. Conflict preserves local file and returns SaveConflict.
    counters.mode.store(2, Ordering::SeqCst);
    let err = store
        .sync_saves("romm:42", SyncDirection::Auto, "", OpContext::detached())
        .await
        .expect_err("conflict must fail with SaveConflict");
    assert!(SaveConflict::of(&err).is_some());
    assert_eq!(std::fs::read(&expected_save).unwrap(), b"LOCAL_V2");

    // 4. ForceUpload resolves conflict with overwrite=true.
    counters.mode.store(3, Ordering::SeqCst);
    store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceUpload,
            "",
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(counters.completed.load(Ordering::SeqCst) >= 3);
}

#[tokio::test]
async fn offline_pending_upload_triggers_conflict_instead_of_clobbering_and_403_sets_scope_error() {
    let phase = Arc::new(AtomicUsize::new(0)); // 0=403, 1=download-while-pending
    let p = phase.clone();

    let server = TestServer::start(move |req| {
        let (path, _) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
        match (req.method.as_str(), path) {
            ("GET", "/api/users/me") => Resp::json(json!({"id": 1, "username": "player"})),
            ("GET", "/api/platforms") => Resp::json(json!([{
                "id": 10,
                "slug": "snes",
                "fs_slug": "snes",
                "name": "Super Nintendo",
                "rom_count": 1
            }])),
            ("GET", "/api/roms") => Resp::json(json!({
                "items": [{
                    "id": 42,
                    "platform_id": 10,
                    "platform_slug": "snes",
                    "name": "Super Metroid",
                    "fs_name": "Super Metroid.sfc",
                    "fs_name_no_ext": "Super Metroid",
                    "fs_extension": "sfc",
                    "fs_size_bytes": 4
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            ("GET", "/api/roms/42/content/Super%20Metroid.sfc") => bytes_resp(b"ROM!"),
            ("POST", "/api/devices") => {
                if p.load(Ordering::SeqCst) == 0 {
                    Resp::status(403)
                } else {
                    Resp::json(json!({"device_id": "dev-2", "name": "Irori"}))
                }
            }
            ("POST", "/api/sync/negotiate") => Resp::json(json!({
                "session_id": 201,
                "operations": [{
                    "action": "download",
                    "rom_id": 42,
                    "save_id": 888,
                    "file_name": "Super Metroid.srm",
                    "slot": "autosave",
                    "emulator": "retroarch",
                    "reason": "server newer",
                    "server_updated_at": "2026-04-18T15:00:00Z",
                    "server_content_hash": md5_hex(b"REMOTE_NEWER")
                }],
                "total_download": 1
            })),
            ("POST", "/api/sync/sessions/201/complete") => {
                Resp::json(json!({"session": {"id": 201, "status": "completed"}}))
            }
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_installed_romm_store(tmp.path(), &server.base(), false).await;

    // RomM games advertise `cloud_save_enabled` so pre-launch/post-exit hooks
    // and Desktop/Big Picture cloud-save actions activate when sync is enabled.
    let romm_game = store.game("romm:42").expect("romm game info");
    assert!(romm_game.cloud_save_enabled);

    // Zero-second failed/cancelled exits never queue spurious pending uploads.
    store.after_exit("romm:42", 0).await.unwrap();
    assert_eq!(store.romm_status().pending_save_uploads, 0);

    // 403 Forbidden sets `save_sync_scope_error` in status snapshot.
    let scope_err = store
        .register_romm_device()
        .await
        .expect_err("403 must report missing scopes");
    assert!(format!("{scope_err:#}").contains("devices.write"));
    assert!(store.romm_status().save_sync_scope_error);

    // Offline edit + pending_upload flag must surface SaveConflict on Download
    // rather than silently overwriting offline progress.
    phase.store(1, Ordering::SeqCst);
    let save_path = roots.retroarch_home.join("saves/Super Metroid.srm");
    std::fs::write(&save_path, b"OFFLINE_PROGRESS").unwrap();
    {
        let mut sync = store.romm.save_sync.write();
        let rec = sync.games.entry(42).or_default();
        rec.pending_upload = true;
        rec.last_synced_md5 = Some(md5_hex(b"OLD_BASELINE"));
    }
    assert_eq!(store.romm_status().pending_save_uploads, 1);

    let err = store
        .sync_saves(
            "romm:42",
            SyncDirection::Download,
            "",
            OpContext::detached(),
        )
        .await
        .expect_err("pending offline upload vs remote download must conflict");
    assert!(SaveConflict::of(&err).is_some());
    assert_eq!(std::fs::read(&save_path).unwrap(), b"OFFLINE_PROGRESS");
}

#[test]
fn archive_guard_rejects_traversal_zip_on_directory_save_download() {
    let tmp = tempfile::tempdir().unwrap();
    let save_dir = tmp.path().join("ppsspp-save");
    let target = SaveTarget {
        engine_id: "ppsspp".into(),
        core: None,
        emulator_tag: "ppsspp".into(),
        kind: SaveTargetKind::GameDirectory {
            save_dir: save_dir.clone(),
            states_dir: None,
            state_kind: StateFileKind::None,
            scoped: true,
        },
        primary_path: Some(save_dir.clone()),
    };

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file("../escape.bin", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    let bad_zip = cursor.into_inner();
    let err = write_downloaded_save(&target, &bad_zip, Some("save.zip"), None)
        .expect_err("path traversal zip must be rejected");
    assert!(format!("{err:#}").contains("unsafe path"));
    assert!(!tmp.path().join("escape.bin").exists());
}

fn common_setup_route(method: &str, path: &str) -> Option<Resp> {
    match (method, path) {
        ("GET", "/api/users/me") => Some(Resp::json(json!({"id": 1, "username": "player"}))),
        ("GET", "/api/platforms") => Some(Resp::json(json!([{
            "id": 10,
            "slug": "snes",
            "fs_slug": "snes",
            "name": "Super Nintendo",
            "rom_count": 1
        }]))),
        ("GET", "/api/roms") => Some(Resp::json(json!({
            "items": [{
                "id": 42,
                "platform_id": 10,
                "platform_slug": "snes",
                "name": "Super Metroid",
                "fs_name": "Super Metroid.sfc",
                "fs_name_no_ext": "Super Metroid",
                "fs_extension": "sfc",
                "fs_size_bytes": 4
            }],
            "total": 1,
            "limit": 200,
            "offset": 0
        }))),
        ("GET", "/api/roms/42/content/Super%20Metroid.sfc") => Some(bytes_resp(b"ROM!")),
        _ => None,
    }
}

#[tokio::test]
async fn other_slot_operation_is_ignored_and_diverged_state_is_preserved() {
    let phase = Arc::new(AtomicUsize::new(0));
    let download_hits = Arc::new(AtomicUsize::new(0));
    let state_upload_hits = Arc::new(AtomicUsize::new(0));
    let p_clone = phase.clone();
    let dl_hits = download_hits.clone();
    let st_up_hits = state_upload_hits.clone();

    let remote_state_bytes = b"REMOTE_NEWER_STATE".to_vec();
    let remote_state_md5 = md5_hex(&remote_state_bytes);
    let remote_state_clone = remote_state_bytes.clone();
    let remote_state_md5_clone = remote_state_md5.clone();
    let autosave_bytes = b"REMOTE_AUTOSAVE".to_vec();
    let autosave_md5 = md5_hex(&autosave_bytes);
    let autosave_clone = autosave_bytes.clone();

    let server = TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or(&req.path);
        if let Some(resp) = common_setup_route(req.method.as_str(), path) {
            return resp;
        }
        match (req.method.as_str(), path) {
            ("POST", "/api/devices") => Resp::json(json!({
                "device_id": "dev-slot-test",
                "name": "Irori Test",
                "platform": "linux"
            })),
            ("POST", "/api/sync/negotiate") => {
                if p_clone.load(Ordering::SeqCst) == 0 {
                    Resp::json(json!({
                        "session_id": 91,
                        "operations": [{
                            "rom_id": 42,
                            "action": "download",
                            "save_id": 999,
                            "slot": "manual-2",
                            "file_name": "Super Metroid.srm"
                        }]
                    }))
                } else {
                    Resp::json(json!({
                        "session_id": 91,
                        "operations": [{
                            "rom_id": 42,
                            "action": "download",
                            "save_id": 998,
                            "slot": "autosave",
                            "file_name": "Super Metroid.srm",
                            "server_content_hash": autosave_md5
                        }]
                    }))
                }
            }
            ("GET", "/api/saves/999/content") => {
                dl_hits.fetch_add(1, Ordering::SeqCst);
                bytes_resp(b"WRONG_SLOT_BYTES")
            }
            ("GET", "/api/saves/998/content") => bytes_resp(&autosave_clone),
            ("POST", "/api/saves/998/downloaded") => Resp::json(json!({"status": "ok"})),
            ("GET", "/api/states") => Resp::json(json!([{
                "id": 500,
                "rom_id": 42,
                "file_name": "Super Metroid.state0",
                "emulator": "retroarch",
                "core": "snes9x",
                "content_hash": remote_state_md5_clone,
                "updated_at": "2099-01-01T00:00:00Z"
            }])),
            ("GET", "/api/states/500/content") => bytes_resp(&remote_state_clone),
            ("POST", "/api/states") => {
                st_up_hits.fetch_add(1, Ordering::SeqCst);
                Resp::json(json!({
                    "id": 501,
                    "rom_id": 42,
                    "file_name": "Super Metroid.state0"
                }))
            }
            ("POST", "/api/sync/sessions/91/complete") => Resp::json(json!({"status": "ok"})),
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_installed_romm_store(tmp.path(), &server.base(), true).await;

    let save_path = roots.retroarch_home.join("saves/Super Metroid.srm");
    std::fs::write(&save_path, b"LOCAL_AUTOSAVE").unwrap();
    let state_path = roots.retroarch_home.join("states/Super Metroid.state0");
    std::fs::write(&state_path, b"LOCAL_DIVERGED_STATE").unwrap();

    // Auto sync: server op for slot "manual-2" must not overwrite "autosave",
    // and diverged local state must not be overwritten or clobber newer remote.
    let msg = store
        .sync_saves("romm:42", SyncDirection::Auto, "", OpContext::detached())
        .await
        .unwrap();
    assert!(msg.contains("up to date"));
    assert_eq!(download_hits.load(Ordering::SeqCst), 0);
    assert_eq!(state_upload_hits.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&save_path).unwrap(), b"LOCAL_AUTOSAVE");
    assert_eq!(std::fs::read(&state_path).unwrap(), b"LOCAL_DIVERGED_STATE");

    // ForceDownload replaces the diverged local state only after saving `<name>.irori-bak`.
    phase.store(1, Ordering::SeqCst);
    store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceDownload,
            "",
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&state_path).unwrap(), b"REMOTE_NEWER_STATE");
    let bak_path = roots
        .retroarch_home
        .join("states/Super Metroid.state0.irori-bak");
    assert_eq!(std::fs::read(&bak_path).unwrap(), b"LOCAL_DIVERGED_STATE");
}

#[tokio::test]
async fn user_override_directory_preserves_sibling_files_and_scoped_dir_converges() {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file("DATA.BIN", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"CLOUD_DIR_DATA").unwrap();
        writer
            .start_file("PARAM.SFO", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"CLOUD_PARAM").unwrap();
        writer.finish().unwrap();
    }
    let cloud_zip = cursor.into_inner();
    let cloud_md5 = irori_romm_api::zip_content_md5_hex(&cloud_zip).unwrap();

    let downloads = Arc::new(AtomicUsize::new(0));
    let uploads = Arc::new(AtomicUsize::new(0));
    let dl_count = downloads.clone();
    let up_count = uploads.clone();
    let cloud_zip_clone = cloud_zip.clone();
    let cloud_md5_clone = cloud_md5.clone();

    let server = TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or(&req.path);
        match (req.method.as_str(), path) {
            ("GET", "/api/users/me") => Resp::json(json!({"id": 1, "username": "player"})),
            ("GET", "/api/platforms") => Resp::json(json!([{
                "id": 20,
                "slug": "psvita",
                "fs_slug": "psvita",
                "name": "PS Vita",
                "rom_count": 1
            }])),
            ("GET", "/api/roms") => Resp::json(json!({
                "items": [{
                    "id": 42,
                    "platform_id": 20,
                    "platform_slug": "psvita",
                    "name": "Persona 4 Golden",
                    "fs_name": "PCSE00001.vpk",
                    "fs_name_no_ext": "PCSE00001",
                    "fs_extension": "vpk",
                    "fs_size_bytes": 4
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            ("GET", "/api/roms/42/content/PCSE00001.vpk") => bytes_resp(b"VPK!"),
            ("POST", "/api/devices") => Resp::json(json!({
                "device_id": "dev-dir-test",
                "name": "Irori Test",
                "platform": "linux"
            })),
            ("POST", "/api/sync/negotiate") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
                let client_hash = body["saves"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|s| s["content_hash"].as_str())
                    .unwrap_or("");
                let action = if client_hash.eq_ignore_ascii_case(&cloud_md5_clone) {
                    "no_op"
                } else {
                    "download"
                };
                Resp::json(json!({
                    "session_id": 77,
                    "operations": [{
                        "rom_id": 42,
                        "action": action,
                        "save_id": 777,
                        "slot": "autosave",
                        "file_name": "save.zip",
                        "server_content_hash": cloud_md5_clone
                    }]
                }))
            }
            ("GET", "/api/saves/777/content") => {
                dl_count.fetch_add(1, Ordering::SeqCst);
                bytes_resp(&cloud_zip_clone)
            }
            ("POST", "/api/saves/777/downloaded") => Resp::json(json!({"status": "ok"})),
            ("POST", "/api/saves") => {
                up_count.fetch_add(1, Ordering::SeqCst);
                Resp::json(json!({
                    "id": 778,
                    "rom_id": 42,
                    "file_name": "save.zip"
                }))
            }
            ("POST", "/api/sync/sessions/77/complete") => Resp::json(json!({"status": "ok"})),
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, _roots) = setup_installed_romm_store(tmp.path(), &server.base(), false).await;

    // 1. User-typed override directory (`scoped: false`): must NEVER delete
    // sibling files (e.g. another game's save) on download.
    let override_dir = tmp.path().join("shared-user-override");
    std::fs::create_dir_all(&override_dir).unwrap();
    std::fs::write(override_dir.join("OTHER_GAME.srm"), b"SIBLING_SAFE").unwrap();
    let override_dir_str = override_dir.to_string_lossy().into_owned();

    let ov_msg = store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceDownload,
            &override_dir_str,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(ov_msg.contains("Downloaded"));
    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    assert_eq!(
        std::fs::read(override_dir.join("OTHER_GAME.srm")).unwrap(),
        b"SIBLING_SAFE",
        "user override directory download must never delete sibling files"
    );
    assert_eq!(
        std::fs::read(override_dir.join("DATA.BIN")).unwrap(),
        b"CLOUD_DIR_DATA"
    );

    // 2. Resolver-derived game-scoped directory (`scoped: true`, Vita3K
    // `ux0/user/00/savedata/PCSE00001`): prunes stale files gated by
    // `fs_guard::check_deletable` so a second Auto sync converges to NoOp.
    let scoped_dir =
        std::path::PathBuf::from(store.default_save_path("romm:42", None).await.unwrap());
    assert!(
        scoped_dir.starts_with(tmp.path()),
        "resolved save dir {} must live inside test roots",
        scoped_dir.display()
    );
    assert!(scoped_dir.ends_with("PCSE00001"));
    std::fs::create_dir_all(scoped_dir.join("old-sub")).unwrap();
    std::fs::write(scoped_dir.join("STALE.BIN"), b"stale").unwrap();
    std::fs::write(scoped_dir.join("old-sub/EXTRA.DAT"), b"extra").unwrap();

    let msg1 = store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceDownload,
            "",
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(msg1.contains("Downloaded"));
    assert_eq!(downloads.load(Ordering::SeqCst), 2);
    assert!(!scoped_dir.join("STALE.BIN").exists());
    assert!(!scoped_dir.join("old-sub").exists());
    assert_eq!(
        std::fs::read(scoped_dir.join("DATA.BIN")).unwrap(),
        b"CLOUD_DIR_DATA"
    );
    assert_eq!(
        std::fs::read(scoped_dir.join("PARAM.SFO")).unwrap(),
        b"CLOUD_PARAM"
    );

    let msg2 = store
        .sync_saves("romm:42", SyncDirection::Auto, "", OpContext::detached())
        .await
        .unwrap();
    assert!(msg2.contains("up to date"));
    assert_eq!(downloads.load(Ordering::SeqCst), 2);
    assert_eq!(uploads.load(Ordering::SeqCst), 0);
}
