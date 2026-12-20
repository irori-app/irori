//! RomM ROMs kept inside a folder that holds one file: RomM names them after
//! the folder (no extension) but serves the inner file, so the install must
//! keep the inner file's name.

use std::sync::Arc;

use irori_core::{AppSettings, EventBus, InstallRequest, OpContext, Outcome, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::state::RommConnectInput;
use crate::EmulationStore;

const TOKEN: &str = "rmm_nested_file_token";
const PAYLOAD: &[u8] = b"NESTED_SINGLE_FILE_ROM_BYTES";

fn rom_json(id: u64, folder: &str, nested_flag: Option<bool>) -> serde_json::Value {
    let mut rom = json!({
        "id": id,
        "platform_id": 1,
        "platform_slug": "snes",
        "name": folder,
        "fs_name": folder,
        "fs_name_no_ext": folder,
        "fs_extension": "",
        "fs_size_bytes": PAYLOAD.len() as u64,
        "has_multiple_files": false
    });
    if let (Some(flag), Some(obj)) = (nested_flag, rom.as_object_mut()) {
        obj.insert("has_nested_single_file".into(), json!(flag));
    }
    rom
}

#[tokio::test]
async fn nested_single_file_install_keeps_the_inner_file_extension() {
    let dir = crate::tests::test_dir("romm-nested-single-file");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();

    let server = TestServer::start(move |req| {
        if req.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "mario"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 2}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                // 80: current RomM flags the folder. 81: an older server (or a
                // catalog synced before the flag) only shows a bare name.
                "items": [
                    rom_json(80, "Kart Racer", Some(true)),
                    rom_json(81, "Kart Racer Deluxe", None)
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/80" => Resp::json(json!({
                "id": 80,
                "fs_name": "Kart Racer",
                "files": [{
                    "id": 800,
                    "rom_id": 80,
                    "file_name": "Kart Racer.sfc",
                    "file_path": "snes/Kart Racer",
                    "file_size_bytes": PAYLOAD.len() as u64
                }]
            })),
            "/api/roms/81" => Resp::json(json!({
                "id": 81,
                "fs_name": "Kart Racer Deluxe",
                "files": [{
                    "id": 810,
                    "rom_id": 81,
                    "file_name": "Kart Racer Deluxe.smc",
                    "file_path": "snes/Kart Racer Deluxe",
                    "file_size_bytes": PAYLOAD.len() as u64
                }]
            })),
            "/api/roms/80/content/Kart%20Racer" | "/api/roms/81/content/Kart%20Racer%20Deluxe" => {
                Resp {
                    status: 200,
                    body: PAYLOAD.to_vec(),
                    headers: vec![("Content-Type".into(), "application/octet-stream".into())],
                    ..Default::default()
                }
            }
            _ => Resp::status(404),
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        romm_download_folder: roms_root.display().to_string(),
        ..Default::default()
    }));
    let store = EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || Arc::new(settings.read().clone())),
        dir.join("config"),
        dir.join("cache"),
    );
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: TOKEN.into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();

    for (app, file) in [
        ("romm:80", "snes/Kart Racer.sfc"),
        ("romm:81", "snes/Kart Racer Deluxe.smc"),
    ] {
        let outcome = store
            .install(app, &InstallRequest::default(), OpContext::detached())
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::Done);
        let expected = roms_root.join(file);
        assert_eq!(std::fs::read(&expected).unwrap(), PAYLOAD, "{app}");
        let entry = store.romm.catalog.read().entries.clone();
        let entry = entry.iter().find(|e| e.app_name == app).unwrap();
        assert_eq!(entry.path, expected, "{app} launches the named file");
    }
    assert!(!roms_root.join("snes/Kart Racer").exists());
    assert!(!roms_root.join("snes/Kart Racer Deluxe").exists());
}
