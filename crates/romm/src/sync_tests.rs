use std::io::{Cursor, Write as _};

use irori_test_server::{Resp, TestServer};
use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::multipart::sanitize_upload_filename;
use crate::{
    Client, ClientConfig, ClientSaveState, DeviceCreateRequest, MAX_SAVE_BYTES, RommError,
    SaveDownloadParams, SaveDownloadedRequest, SaveUploadParams, StateUploadParams, SyncAction,
    SyncCompleteRequest, SyncNegotiateRequest, md5_file, md5_hex, validate_server_url,
    zip_content_md5_hex,
};

fn sync_client(base: &str, token: &str) -> Client {
    let url = validate_server_url(base, false).expect("valid local test server URL");
    Client::new(ClientConfig::new(url, token)).expect("build test client")
}

#[test]
fn md5_and_zip_content_md5_match_romm_canonical_algorithm() {
    assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5_hex(b"hello"), "5d41402abc4b2a76b9719d911017c592");
    let raw = b"hello save bytes";
    assert_eq!(md5_hex(raw), "05e34fe2454d5b53e086fce055585fff");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("game.srm");
    std::fs::write(&file, raw).unwrap();
    assert_eq!(md5_file(&file).unwrap(), md5_hex(raw));

    // Build two zips with different entry insertion orders; canonical hash must match.
    let make_zip = |entries: &[(&str, &[u8])]| {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    };

    let zip_a = make_zip(&[("b.bin", b"beta"), ("a/one.sav", b"alpha")]);
    let zip_b = make_zip(&[("a/one.sav", b"alpha"), ("b.bin", b"beta")]);
    let hash_a = zip_content_md5_hex(&zip_a).unwrap();
    let hash_b = zip_content_md5_hex(&zip_b).unwrap();
    assert_eq!(hash_a, hash_b);

    let expected_lines = format!(
        "a/one.sav:{}\nb.bin:{}",
        md5_hex(b"alpha"),
        md5_hex(b"beta")
    );
    assert_eq!(hash_a, md5_hex(expected_lines.as_bytes()));
}

#[test]
fn multipart_upload_filename_strips_traversal_and_control_chars() {
    assert_eq!(sanitize_upload_filename("../../evil.srm"), "evil.srm");
    assert_eq!(
        sanitize_upload_filename(r"C:\Users\me\mario.srm"),
        "mario.srm"
    );
    assert_eq!(sanitize_upload_filename("bad\"name\r\n.sav"), "badname.sav");
    assert_eq!(sanitize_upload_filename(".."), "save.bin");
    assert_eq!(sanitize_upload_filename(""), "save.bin");
}

#[tokio::test]
async fn device_registration_negotiation_and_save_transfer_roundtrip() {
    let server = TestServer::start(|req| {
        if req.header("authorization") != Some("Bearer rmm_sync_token") {
            return Resp::status(401);
        }
        let (path, q) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
        match (req.method.as_str(), path) {
            ("POST", "/api/devices") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(body["client"], "irori");
                assert_eq!(body["sync_mode"], "api");
                Resp::json(json!({
                    "device_id": "3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34",
                    "name": body["name"],
                    "created_at": "2026-04-18T09:00:00Z",
                    "sync_enabled": true
                }))
            }
            ("POST", "/api/sync/negotiate") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(body["device_id"], "3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34");
                assert_eq!(body["rom_ids"], json!([1234]));
                Resp::json(json!({
                    "session_id": 42,
                    "operations": [{
                        "action": "download",
                        "rom_id": 1234,
                        "save_id": 99,
                        "file_name": "mario.srm",
                        "slot": "autosave",
                        "emulator": "retroarch",
                        "reason": "server save is newer",
                        "server_updated_at": "2026-04-18T10:00:00Z",
                        "server_content_hash": "e4d909c290d0fb1ca068ffaddf22cbd0"
                    }],
                    "total_upload": 0,
                    "total_download": 1,
                    "total_conflict": 0,
                    "total_no_op": 0,
                    "total_delete": 0
                }))
            }
            ("POST", "/api/saves") => {
                assert!(q.contains("rom_id=1234"));
                assert!(q.contains("slot=autosave"));
                assert!(q.contains("overwrite=false"));
                assert!(q.contains("autocleanup=true"));
                assert!(q.contains("autocleanup_limit=10"));
                let ct = req.header("content-type").unwrap_or("");
                assert!(ct.starts_with("multipart/form-data; boundary="));
                let body_str = String::from_utf8_lossy(&req.body);
                assert!(body_str.contains("name=\"saveFile\"; filename=\"mario.srm\""));
                assert!(body_str.contains("SRAMDATA"));
                Resp::json(json!({
                    "id": 100,
                    "rom_id": 1234,
                    "file_name": "mario.srm",
                    "file_size_bytes": 8,
                    "slot": "autosave",
                    "emulator": "retroarch",
                    "content_hash": md5_hex(b"SRAMDATA")
                }))
            }
            ("GET", "/api/saves/99/content") => {
                assert!(q.contains("optimistic=false"));
                assert!(q.contains("session_id=42"));
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/octet-stream".into()),
                        (
                            "Content-Disposition".into(),
                            "attachment; filename=\"../../mario.srm\"".into(),
                        ),
                        ("X-Save-Path".into(), "snes/mario.srm".into()),
                    ],
                    body: b"CLOUD_SRAM".to_vec(),
                    ..Default::default()
                }
            }
            ("POST", "/api/saves/99/downloaded") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(body["device_id"], "3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34");
                assert_eq!(body["content_hash"], md5_hex(b"CLOUD_SRAM"));
                Resp::status(204)
            }
            ("POST", "/api/sync/sessions/42/complete") => {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(body["operations_completed"], 1);
                assert_eq!(body["operations_failed"], 0);
                Resp::json(json!({
                    "session": {
                        "id": 42,
                        "device_id": "3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34",
                        "status": "completed",
                        "operations_planned": 1,
                        "operations_completed": 1,
                        "operations_failed": 0
                    }
                }))
            }
            _ => Resp::status(404),
        }
    });

    let client = sync_client(&server.base(), "rmm_sync_token");
    let dev = client
        .register_device(&DeviceCreateRequest::for_irori(
            "Deck",
            "linux",
            "1.7.0",
            Some("steamdeck".into()),
        ))
        .await
        .unwrap();
    assert_eq!(dev.device_id, "3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34");

    let neg = client
        .negotiate_sync(&SyncNegotiateRequest {
            device_id: Some(dev.device_id.clone()),
            saves: vec![ClientSaveState {
                rom_id: 1234,
                file_name: "mario.srm".into(),
                slot: Some("autosave".into()),
                emulator: Some("retroarch".into()),
                content_hash: Some(md5_hex(b"SRAMDATA")),
                updated_at: "2026-04-18T09:42:01Z".into(),
                file_size_bytes: 8,
            }],
            rom_ids: Some(vec![1234]),
            restore_unlisted: false,
            emulators: Some(vec!["retroarch".into()]),
            cores: Some(vec!["snes9x".into()]),
        })
        .await
        .unwrap();
    assert_eq!(neg.session_id, 42);
    assert_eq!(neg.operations.len(), 1);
    assert_eq!(neg.operations[0].action, SyncAction::Download);

    let dl = client
        .download_save_content(&SaveDownloadParams {
            save_id: 99,
            device_id: Some(dev.device_id.clone()),
            session_id: Some(42),
            optimistic: false,
        })
        .await
        .unwrap();
    assert_eq!(dl.bytes, b"CLOUD_SRAM");
    assert_eq!(dl.file_name.as_deref(), Some("mario.srm"));
    assert_eq!(dl.save_path_header.as_deref(), Some("snes/mario.srm"));

    client
        .confirm_save_downloaded(
            99,
            &SaveDownloadedRequest {
                device_id: dev.device_id.clone(),
                content_hash: Some(md5_hex(&dl.bytes)),
            },
        )
        .await
        .unwrap();

    let up = client
        .upload_save(
            &SaveUploadParams {
                rom_id: 1234,
                file_name: "../mario.srm".into(),
                slot: Some("autosave".into()),
                emulator: Some("retroarch".into()),
                core: Some("snes9x".into()),
                device_id: Some(dev.device_id.clone()),
                content_hash: Some(md5_hex(b"SRAMDATA")),
                session_id: Some(42),
                overwrite: false,
                autocleanup: true,
                autocleanup_limit: 10,
                ..Default::default()
            },
            b"SRAMDATA",
        )
        .await
        .unwrap();
    assert_eq!(up.id, 100);

    let done = client
        .complete_sync_session(
            42,
            &SyncCompleteRequest {
                operations_completed: 1,
                operations_failed: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(done.session.status, "completed");
}

#[tokio::test]
async fn state_listing_download_and_upload_roundtrip() {
    let server = TestServer::start(|req| {
        if req.header("authorization") != Some("Bearer rmm_sync_token") {
            return Resp::status(401);
        }
        let (path, q) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
        match (req.method.as_str(), path) {
            ("GET", "/api/states") => Resp::json(json!([
                {
                    "id": 501,
                    "rom_id": 1234,
                    "file_name": "mario.state1",
                    "file_size_bytes": 10,
                    "emulator": "retroarch",
                    "core": "snes9x",
                    "content_hash": md5_hex(b"STATEDATA1"),
                    "origin_device_id": "other-dev"
                }
            ])),
            ("POST", "/api/states") => {
                assert!(q.contains("rom_id=1234"));
                assert!(q.contains("core=snes9x"));
                let body_str = String::from_utf8_lossy(&req.body);
                assert!(body_str.contains("name=\"stateFile\"; filename=\"mario.state1\""));
                Resp::json(json!({
                    "id": 502,
                    "rom_id": 1234,
                    "file_name": "mario.state1",
                    "file_size_bytes": 10,
                    "emulator": "retroarch",
                    "core": "snes9x",
                    "content_hash": md5_hex(b"STATEDATA1")
                }))
            }
            ("GET", "/api/states/501/content") => Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/octet-stream".into()),
                    (
                        "Content-Disposition".into(),
                        "attachment; filename=\"mario.state1\"".into(),
                    ),
                ],
                body: b"STATEDATA1".to_vec(),
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });

    let client = sync_client(&server.base(), "rmm_sync_token");
    let states = client.list_states(1234).await.unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].core.as_deref(), Some("snes9x"));

    let st_dl = client.download_state_content(501).await.unwrap();
    assert_eq!(st_dl.bytes, b"STATEDATA1");

    let st_up = client
        .upload_state(
            &StateUploadParams {
                rom_id: 1234,
                file_name: "mario.state1".into(),
                emulator: Some("retroarch".into()),
                core: Some("snes9x".into()),
                device_id: Some("dev-1".into()),
                ..Default::default()
            },
            b"STATEDATA1",
        )
        .await
        .unwrap();
    assert_eq!(st_up.id, 502);
}

#[tokio::test]
async fn conflict_409_payload_too_large_413_and_size_cap_map_to_typed_errors() {
    let server = TestServer::start(|req| {
        let (path, _) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
        match path {
            "/api/saves" => Resp {
                status: 409,
                headers: vec![("Content-Type".into(), "application/json".into())],
                body: br#"{"detail":"slot moved since last sync"}"#.to_vec(),
                ..Default::default()
            },
            "/api/states" => Resp::status(413),
            _ => Resp::status(403),
        }
    });

    let client = sync_client(&server.base(), "rmm_sync_token");
    let conflict = client
        .upload_save(
            &SaveUploadParams {
                rom_id: 1,
                file_name: "a.srm".into(),
                slot: Some("autosave".into()),
                ..Default::default()
            },
            b"data",
        )
        .await
        .expect_err("409 should return Conflict");
    assert!(matches!(
        conflict,
        RommError::Conflict { ref message, .. } if message.contains("slot moved")
    ));

    let too_large = client
        .upload_state(
            &StateUploadParams {
                rom_id: 1,
                file_name: "a.state1".into(),
                ..Default::default()
            },
            b"huge",
        )
        .await
        .expect_err("413 should return PayloadTooLarge");
    assert!(matches!(too_large, RommError::PayloadTooLarge));

    let forbidden = client
        .register_device(&DeviceCreateRequest::for_irori(
            "PC", "linux", "1.7.0", None,
        ))
        .await
        .expect_err("403 should return Forbidden");
    assert!(matches!(forbidden, RommError::Forbidden));

    // Local MAX_SAVE_BYTES cap must reject oversized uploads before hitting the wire.
    let oversized = vec![0u8; MAX_SAVE_BYTES + 1];
    let err = client
        .upload_save(
            &SaveUploadParams {
                rom_id: 1,
                file_name: "huge.srm".into(),
                ..Default::default()
            },
            &oversized,
        )
        .await
        .expect_err("payload over MAX_SAVE_BYTES must fail locally");
    assert!(matches!(
        err,
        RommError::SaveTooLarge {
            limit: MAX_SAVE_BYTES
        }
    ));
}
