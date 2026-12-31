//! Regression tests for `Backend::save_locations_for` (`default_save_path`
//! roundtrip), `SyncDirection::ForceDownload` when local is newer, explicit
//! single-file extension overrides (`.bup`), and Dolphin `SharedContainer`
//! safety.

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, SaveConflict, Store as _, SyncDirection,
};
use irori_engines::cheevos::Roots;
use irori_engines::host::Os;
use irori_engines::saves::{SaveTarget, SaveTargetKind};
use irori_romm_api::md5_hex;
use irori_settings_schema::{AppSettings, OpContext};
use irori_test_server::{Resp, TestServer};
use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::EmulationStore;
use crate::romm::RommConnectInput;
use crate::romm::save_io::{read_local_save, write_downloaded_save};

fn bytes_resp(data: &[u8]) -> Resp {
    Resp {
        status: 200,
        body: data.to_vec(),
        ..Default::default()
    }
}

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

async fn setup_store(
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
            api_token: "rmm_test_edge".into(),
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

#[tokio::test]
async fn default_save_path_preserves_state_sync_and_force_download_when_local_newer() {
    let force_dl_saw_empty_saves = Arc::new(AtomicBool::new(false));
    let force_dl_flag = force_dl_saw_empty_saves.clone();
    let cloud_bytes = b"CLOUD_OLDER_V1".to_vec();
    let cloud_md5 = md5_hex(&cloud_bytes);
    let cloud_clone = cloud_bytes.clone();
    let cloud_md5_clone = cloud_md5.clone();
    let state_bytes = b"RA_STATE_CLOUD".to_vec();
    let state_md5 = md5_hex(&state_bytes);
    let state_clone = state_bytes.clone();
    let state_md5_clone = state_md5.clone();

    let server = TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or(&req.path);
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
            ("POST", "/api/devices") => Resp::json(json!({
                "device_id": "dev-edge-1",
                "name": "Irori Edge"
            })),
            ("POST", "/api/sync/negotiate") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
                let saves_empty = body["saves"]
                    .as_array()
                    .map(|a| a.is_empty())
                    .unwrap_or(true);
                let restore_unlisted = body["restore_unlisted"].as_bool().unwrap_or(false);
                if saves_empty && restore_unlisted {
                    force_dl_flag.store(true, Ordering::SeqCst);
                    Resp::json(json!({
                        "session_id": 201,
                        "operations": [{
                            "rom_id": 42,
                            "action": "download",
                            "save_id": 800,
                            "slot": "autosave",
                            "file_name": "Super Metroid.srm",
                            "server_content_hash": cloud_md5_clone
                        }]
                    }))
                } else {
                    // Simulate RomM when local is newer than cloud: action=upload, save_id=null.
                    Resp::json(json!({
                        "session_id": 201,
                        "operations": [{
                            "rom_id": 42,
                            "action": "upload",
                            "save_id": null,
                            "slot": "autosave",
                            "file_name": "Super Metroid.srm"
                        }]
                    }))
                }
            }
            ("POST", "/api/saves") => Resp::json(json!({
                "id": 801,
                "rom_id": 42,
                "file_name": "Super Metroid.srm"
            })),
            ("GET", "/api/saves/800/content") => bytes_resp(&cloud_clone),
            ("POST", "/api/saves/800/downloaded") => Resp::json(json!({"status": "ok"})),
            ("GET", "/api/states") => Resp::json(json!([{
                "id": 600,
                "rom_id": 42,
                "file_name": "Super Metroid.state0",
                "emulator": "retroarch",
                "core": "snes9x",
                "content_hash": state_md5_clone,
                "updated_at": "2026-04-20T12:00:00Z"
            }])),
            ("GET", "/api/states/600/content") => bytes_resp(&state_clone),
            ("POST", "/api/sync/sessions/201/complete") => Resp::json(json!({"status": "ok"})),
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_store(tmp.path(), &server.base(), true).await;

    // Mirror `Backend::save_locations_for` -> `store.sync_saves(..., &default_path, ...)`.
    let default_path = store.default_save_path("romm:42", None).await.unwrap();
    let save_path = PathBuf::from(&default_path);
    std::fs::write(&save_path, b"LOCAL_NEWER_V99").unwrap();

    // 1. Passing `default_path` must NOT collapse into `resolve_override`:
    // save-state sync still resolves RetroArch `states_dir` and downloads `.state0`.
    let msg = store
        .sync_saves(
            "romm:42",
            SyncDirection::Auto,
            &default_path,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(msg.contains("1 save states synced"));
    let state_path = roots.retroarch_home.join("states/Super Metroid.state0");
    assert_eq!(std::fs::read(&state_path).unwrap(), b"RA_STATE_CLOUD");

    // 2. ForceDownload when local is newer negotiates with `saves: []` and
    // `restore_unlisted: true` so RomM returns `save_id: 800` and restores cloud.
    let dl_msg = store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceDownload,
            &default_path,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(dl_msg.contains("Downloaded"));
    assert!(force_dl_saw_empty_saves.load(Ordering::SeqCst));
    assert_eq!(std::fs::read(&save_path).unwrap(), b"CLOUD_OLDER_V1");
}

#[tokio::test]
async fn default_save_path_preserves_scoped_pruning_and_explicit_bup_override() {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file("DATA.BIN", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"VITA_CLOUD").unwrap();
        writer.finish().unwrap();
    }
    let cloud_zip = cursor.into_inner();
    let cloud_zip_md5 = irori_romm_api::zip_content_md5_hex(&cloud_zip).unwrap();

    let uploaded_bup = Arc::new(AtomicBool::new(false));
    let bup_flag = uploaded_bup.clone();
    let dl_count = Arc::new(AtomicUsize::new(0));
    let dls = dl_count.clone();
    let zip_clone = cloud_zip.clone();
    let zip_md5_clone = cloud_zip_md5.clone();
    let bup_cloud = b"BUP_FROM_CLOUD".to_vec();
    let bup_cloud_md5 = md5_hex(&bup_cloud);
    let bup_cloud_clone = bup_cloud.clone();
    let bup_cloud_md5_clone = bup_cloud_md5.clone();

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
                "device_id": "dev-edge-2",
                "name": "Irori Edge"
            })),
            ("POST", "/api/sync/negotiate") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
                let save0 = body["saves"].as_array().and_then(|a| a.first());
                let fname = save0.and_then(|s| s["file_name"].as_str()).unwrap_or("");
                let chash = save0.and_then(|s| s["content_hash"].as_str()).unwrap_or("");
                if fname == "nights.bup" {
                    Resp::json(json!({
                        "session_id": 301,
                        "operations": [{
                            "rom_id": 42,
                            "action": "upload",
                            "save_id": null,
                            "slot": "autosave",
                            "file_name": "nights.bup"
                        }]
                    }))
                } else if body["restore_unlisted"].as_bool().unwrap_or(false) {
                    Resp::json(json!({
                        "session_id": 301,
                        "operations": [{
                            "rom_id": 42,
                            "action": "download",
                            "save_id": 902,
                            "slot": "autosave",
                            "file_name": "remote.srm",
                            "server_content_hash": bup_cloud_md5_clone
                        }]
                    }))
                } else {
                    let action = if chash.eq_ignore_ascii_case(&zip_md5_clone) {
                        "no_op"
                    } else {
                        "download"
                    };
                    Resp::json(json!({
                        "session_id": 301,
                        "operations": [{
                            "rom_id": 42,
                            "action": action,
                            "save_id": 901,
                            "slot": "autosave",
                            "file_name": "save.zip",
                            "server_content_hash": zip_md5_clone
                        }]
                    }))
                }
            }
            ("GET", "/api/saves/901/content") => {
                dls.fetch_add(1, Ordering::SeqCst);
                bytes_resp(&zip_clone)
            }
            ("GET", "/api/saves/902/content") => bytes_resp(&bup_cloud_clone),
            ("POST", "/api/saves/901/downloaded") | ("POST", "/api/saves/902/downloaded") => {
                Resp::json(json!({"status": "ok"}))
            }
            ("POST", "/api/saves") => {
                let raw = String::from_utf8_lossy(&req.body);
                if raw.contains("filename=\"nights.bup\"") && raw.contains("BUP_LOCAL") {
                    bup_flag.store(true, Ordering::SeqCst);
                }
                Resp::json(json!({
                    "id": 903,
                    "rom_id": 42,
                    "file_name": "nights.bup"
                }))
            }
            ("POST", "/api/sync/sessions/301/complete") => Resp::json(json!({"status": "ok"})),
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, _roots) = setup_store(tmp.path(), &server.base(), false).await;

    // 1. Passing `default_save_path` (as `Backend::sync_saves` does) keeps
    // `scoped: true` so stale files in Vita3K savedata are pruned and second sync is NoOp.
    let default_path = store.default_save_path("romm:42", None).await.unwrap();
    let scoped_dir = PathBuf::from(&default_path);
    std::fs::create_dir_all(&scoped_dir).unwrap();
    std::fs::write(scoped_dir.join("STALE.BIN"), b"stale").unwrap();
    let stale_md5 = md5_hex(format!("STALE.BIN:{}", md5_hex(b"stale")).as_bytes());
    store
        .romm
        .save_sync
        .write()
        .games
        .entry(42)
        .or_default()
        .last_synced_md5 = Some(stale_md5);

    store
        .sync_saves(
            "romm:42",
            SyncDirection::Auto,
            &default_path,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(!scoped_dir.join("STALE.BIN").exists());
    assert_eq!(
        std::fs::read(scoped_dir.join("DATA.BIN")).unwrap(),
        b"VITA_CLOUD"
    );

    let msg2 = store
        .sync_saves(
            "romm:42",
            SyncDirection::Auto,
            &default_path,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(msg2.contains("up to date"));
    assert_eq!(dl_count.load(Ordering::SeqCst), 1);

    // 2. Explicit `.bup` file override uploads `nights.bup` and downloads back
    // to `nights.bup` (never `nights.srm`).
    let bup_dir = tmp.path().join("saturn");
    std::fs::create_dir_all(&bup_dir).unwrap();
    let bup_path = bup_dir.join("nights.bup");
    std::fs::write(&bup_path, b"BUP_LOCAL").unwrap();
    let bup_str = bup_path.to_string_lossy().into_owned();

    store
        .sync_saves(
            "romm:42",
            SyncDirection::Auto,
            &bup_str,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(uploaded_bup.load(Ordering::SeqCst));

    store
        .sync_saves(
            "romm:42",
            SyncDirection::ForceDownload,
            &bup_str,
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&bup_path).unwrap(), b"BUP_FROM_CLOUD");
    assert!(!bup_dir.join("nights.srm").exists());
}

#[test]
fn shared_container_refuses_read_and_write_without_touching_sibling_gci() {
    let tmp = tempfile::tempdir().unwrap();
    let card_a = tmp.path().join("GC/USA/Card A");
    std::fs::create_dir_all(&card_a).unwrap();
    let sibling = card_a.join("01-GM4E-Kart.gci");
    std::fs::write(&sibling, b"SIBLING_GC_PROGRESS").unwrap();

    let target = SaveTarget {
        engine_id: "dolphin".into(),
        core: None,
        emulator_tag: "dolphin".into(),
        kind: SaveTargetKind::SharedContainer {
            container_path: card_a.clone(),
            reason: "shared GCI folder".into(),
        },
        primary_path: None,
    };

    assert!(read_local_save(&target).is_err());
    assert!(write_downloaded_save(&target, b"ZIP", Some("save.zip"), None).is_err());
    assert_eq!(std::fs::read(&sibling).unwrap(), b"SIBLING_GC_PROGRESS");
}

#[tokio::test]
async fn first_sync_and_out_of_band_edit_return_conflict_instead_of_overwriting() {
    let cloud_bytes = b"REMOTE_CLOUD_SAVE".to_vec();
    let cloud_md5 = md5_hex(&cloud_bytes);
    let cloud_md5_srv = cloud_md5.clone();
    let download_hits = Arc::new(AtomicUsize::new(0));
    let dl_hits = download_hits.clone();

    let server = TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or(&req.path);
        match (req.method.as_str(), path) {
            ("GET", "/api/users/me") => Resp::json(json!({"id": 1, "username": "player"})),
            ("GET", "/api/platforms") => Resp::json(json!([{
                "id": 10, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1
            }])),
            ("GET", "/api/roms") => Resp::json(json!({
                "items": [{
                    "id": 42, "platform_id": 10, "platform_slug": "snes",
                    "name": "Super Metroid", "fs_name": "Super Metroid.sfc",
                    "fs_name_no_ext": "Super Metroid", "fs_extension": "sfc", "fs_size_bytes": 4
                }],
                "total": 1, "limit": 200, "offset": 0
            })),
            ("GET", "/api/roms/42/content/Super%20Metroid.sfc") => bytes_resp(b"ROM!"),
            ("POST", "/api/devices") => Resp::json(json!({"device_id": "dev-3way", "name": "PC"})),
            ("POST", "/api/sync/negotiate") => Resp::json(json!({
                "session_id": 501,
                "operations": [{
                    "action": "download", "rom_id": 42, "save_id": 88,
                    "file_name": "Super Metroid.srm", "slot": "autosave",
                    "emulator": "retroarch", "reason": "server newer",
                    "server_updated_at": "2026-04-18T12:00:00Z",
                    "server_content_hash": cloud_md5_srv
                }],
                "total_download": 1
            })),
            ("GET", "/api/saves/88/content") => {
                dl_hits.fetch_add(1, Ordering::SeqCst);
                bytes_resp(b"REMOTE_CLOUD_SAVE")
            }
            ("POST", "/api/sync/sessions/501/complete") => {
                Resp::json(json!({"session": {"id": 501, "status": "completed"}}))
            }
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_store(tmp.path(), &server.base(), false).await;
    let save_path = roots.retroarch_home.join("saves/Super Metroid.srm");
    std::fs::write(&save_path, b"EXISTING_20H_LOCAL_SAVE").unwrap();

    // Case 1: First-time sync (last_synced_md5 == None, pending_upload == false)
    // must raise SaveConflict on Download, Auto, and Upload instead of clobbering.
    for dir in [
        SyncDirection::Download,
        SyncDirection::Auto,
        SyncDirection::Upload,
    ] {
        let err = store
            .sync_saves("romm:42", dir, "", OpContext::detached())
            .await
            .expect_err("first sync with pre-existing local save must raise SaveConflict");
        assert!(
            SaveConflict::of(&err).is_some(),
            "expected conflict for {dir:?}"
        );
    }
    assert_eq!(
        std::fs::read(&save_path).unwrap(),
        b"EXISTING_20H_LOCAL_SAVE"
    );
    assert_eq!(download_hits.load(Ordering::SeqCst), 0);

    // Case 2: Previously synced baseline, then out-of-band edit (pending_upload == false)
    // must also raise SaveConflict on Download and Upload.
    {
        let mut sync = store.romm.save_sync.write();
        let rec = sync.games.entry(42).or_default();
        rec.last_synced_md5 = Some(md5_hex(b"OLD_BASELINE"));
        rec.pending_upload = false;
    }
    for dir in [SyncDirection::Download, SyncDirection::Upload] {
        let err = store
            .sync_saves("romm:42", dir, "", OpContext::detached())
            .await
            .expect_err("out-of-band edit must raise SaveConflict");
        assert!(
            SaveConflict::of(&err).is_some(),
            "expected conflict for {dir:?}"
        );
    }
    assert_eq!(download_hits.load(Ordering::SeqCst), 0);

    // Case 3: Matching content hash on local & server treats Download as clean no-op.
    std::fs::write(&save_path, &cloud_bytes).unwrap();
    store
        .sync_saves(
            "romm:42",
            SyncDirection::Download,
            "",
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(download_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn sync_pending_romm_saves_uses_upload_only_and_serializes_state_writes() {
    let download_hits = Arc::new(AtomicUsize::new(0));
    let dl_hits = download_hits.clone();

    let server = TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or(&req.path);
        match (req.method.as_str(), path) {
            ("GET", "/api/users/me") => Resp::json(json!({"id": 1, "username": "player"})),
            ("GET", "/api/platforms") => Resp::json(json!([{
                "id": 10, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1
            }])),
            ("GET", "/api/roms") => Resp::json(json!({
                "items": [{
                    "id": 42, "platform_id": 10, "platform_slug": "snes",
                    "name": "Super Metroid", "fs_name": "Super Metroid.sfc",
                    "fs_name_no_ext": "Super Metroid", "fs_extension": "sfc", "fs_size_bytes": 4
                }],
                "total": 1, "limit": 200, "offset": 0
            })),
            ("GET", "/api/roms/42/content/Super%20Metroid.sfc") => bytes_resp(b"ROM!"),
            ("POST", "/api/devices") => Resp::json(json!({"device_id": "dev-pend", "name": "PC"})),
            ("POST", "/api/sync/negotiate") => Resp::json(json!({
                "session_id": 601,
                "operations": [{
                    "action": "download", "rom_id": 42, "save_id": 99,
                    "file_name": "Super Metroid.srm", "slot": "autosave",
                    "emulator": "retroarch", "reason": "server newer",
                    "server_updated_at": "2026-04-18T12:00:00Z",
                    "server_content_hash": md5_hex(b"REMOTE_NEWER")
                }],
                "total_download": 1
            })),
            ("GET", "/api/saves/99/content") => {
                dl_hits.fetch_add(1, Ordering::SeqCst);
                bytes_resp(b"REMOTE_NEWER")
            }
            ("POST", "/api/sync/sessions/601/complete") => {
                Resp::json(json!({"session": {"id": 601, "status": "completed"}}))
            }
            _ => Resp::status(404),
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let (store, roots) = setup_store(tmp.path(), &server.base(), false).await;
    let save_path = roots.retroarch_home.join("saves/Super Metroid.srm");
    std::fs::write(&save_path, b"LOCAL_OFFLINE_SAVE").unwrap();
    {
        let mut sync = store.romm.save_sync.write();
        sync.games.entry(42).or_default().pending_upload = true;
    }

    // Pending flush must run Upload-only and report a conflict rather than
    // downloading over local progress without a Backend::snapshot_saves backup.
    let report = store.sync_pending_romm_saves().await.unwrap();
    assert_eq!(report.synced, 0);
    assert_eq!(report.conflicts, 1);
    assert_eq!(report.failed, 0);
    assert_eq!(download_hits.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&save_path).unwrap(), b"LOCAL_OFFLINE_SAVE");

    // Concurrent save_save_sync writes must serialize cleanly via save_sync_lock.
    let mut handles = Vec::new();
    for i in 0..8 {
        let s = store.clone();
        handles.push(tokio::spawn(async move {
            {
                let mut sync = s.romm.save_sync.write();
                sync.device_name = format!("Device-{i}");
            }
            s.romm.save_save_sync().await.unwrap();
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    let raw = std::fs::read_to_string(&store.romm.save_sync_file).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(
        parsed["deviceName"]
            .as_str()
            .unwrap()
            .starts_with("Device-")
    );
}
