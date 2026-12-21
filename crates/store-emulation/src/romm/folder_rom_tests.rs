//! ROMs RomM keeps in a folder. The catalog lists them as one file named
//! after the folder, with the flags RomM really sends (`has_nested_single_file`
//! true, `has_multiple_files` false, even with a `soundtrack/` subfolder).
//! RomM serves one file as is and several as a ZIP; the install must end with
//! a launchable, correctly named file either way, also when
//! `GET /api/roms/{id}` fails.

use std::sync::Arc;

use irori_core::{AppSettings, EventBus, InstallRequest, OpContext, Outcome, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::state::RommConnectInput;
use crate::EmulationStore;

const TOKEN: &str = "rmm_nested_file_token";
const PAYLOAD: &[u8] = b"NESTED_SINGLE_FILE_ROM_BYTES";

fn rom_json(id: u64, folder: &str) -> serde_json::Value {
    json!({
        "id": id,
        "platform_id": 1,
        "platform_slug": "snes",
        "name": folder,
        "fs_name": folder,
        "fs_name_no_ext": folder,
        "fs_extension": "",
        "fs_size_bytes": PAYLOAD.len() as u64,
        "has_simple_single_file": false,
        "has_nested_single_file": true,
        "has_multiple_files": false
    })
}

#[tokio::test]
async fn one_file_folder_rom_keeps_its_real_file_name() {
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
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 3}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                // 80: named from the file list. 81: a folder name that looks
                // like it has an extension. 82: the file list request fails,
                // so the download's `Content-Disposition` names the file.
                "items": [
                    rom_json(80, "Kart Racer"),
                    rom_json(81, "Kart Racer v1.2"),
                    rom_json(82, "Kart Racer World")
                ],
                "total": 3,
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
                "fs_name": "Kart Racer v1.2",
                "files": [{
                    "id": 810,
                    "rom_id": 81,
                    "file_name": "Kart Racer v1.2.smc",
                    "file_path": "snes/Kart Racer v1.2",
                    "file_size_bytes": PAYLOAD.len() as u64
                }]
            })),
            "/api/roms/80/content/Kart%20Racer" | "/api/roms/81/content/Kart%20Racer%20v1.2" => {
                Resp {
                    status: 200,
                    body: PAYLOAD.to_vec(),
                    headers: vec![("Content-Type".into(), "application/octet-stream".into())],
                    ..Default::default()
                }
            }
            "/api/roms/82" => Resp::status(502),
            "/api/roms/82/content/Kart%20Racer%20World" => Resp {
                status: 200,
                body: PAYLOAD.to_vec(),
                headers: vec![
                    ("Content-Type".into(), "application/octet-stream".into()),
                    (
                        "Content-Disposition".into(),
                        "attachment; filename=\"Kart%20Racer%20World.sfc\"; \
                         filename*=UTF-8''Kart%20Racer%20World.sfc"
                            .into(),
                    ),
                ],
                ..Default::default()
            },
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
        ("romm:81", "snes/Kart Racer v1.2.smc"),
        ("romm:82", "snes/Kart Racer World.sfc"),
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
    assert!(!roms_root.join("snes/Kart Racer v1.2").exists());
    assert!(!roms_root.join("snes/Kart Racer World").exists());
}

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;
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

/// A folder ROM with more than its game file (here a `soundtrack/`
/// subfolder) is served as a ZIP, so it must land in its own folder with the
/// game file as the launch target, whether or not `GET /api/roms/{id}` works.
#[tokio::test]
async fn folder_rom_with_extra_files_installs_into_its_own_folder() {
    let dir = crate::tests::test_dir("romm-folder-rom-extra-files");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();
    let served_zip = zip_bytes(&[
        ("soundtrack/01 Title.mp3", b"MP3"),
        ("Boxing Zero.sfc", PAYLOAD),
        ("Boxing Zero.m3u", b"Boxing Zero.sfc\n"),
    ]);
    let served_zip_srv = served_zip.clone();

    let server = TestServer::start(move |req| {
        if req.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
            return Resp::status(401);
        }
        let octets = |body: &[u8]| Resp {
            status: 200,
            body: body.to_vec(),
            headers: vec![("Content-Type".into(), "application/octet-stream".into())],
            ..Default::default()
        };
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "mac"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 2}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => Resp::json(json!({
                "items": [
                    rom_json(90, "Boxing Turbo"),
                    rom_json(91, "Boxing Zero")
                ],
                "total": 2,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/90" => Resp::json(json!({
                "id": 90,
                "fs_name": "Boxing Turbo",
                "files": [
                    {"id": 900, "rom_id": 90, "file_name": "Boxing Turbo.sfc", "file_path": "Boxing Turbo.sfc", "file_size_bytes": PAYLOAD.len() as u64},
                    {"id": 901, "rom_id": 90, "file_name": "01 Title.mp3", "file_path": "soundtrack/01 Title.mp3", "file_size_bytes": 3}
                ]
            })),
            "/api/roms/900/files/content/Boxing%20Turbo.sfc" => octets(PAYLOAD),
            "/api/roms/901/files/content/01%20Title.mp3" => octets(b"MP3"),
            "/api/roms/91" => Resp::status(502),
            "/api/roms/91/content/Boxing%20Zero" => Resp {
                status: 200,
                body: served_zip_srv.clone(),
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    (
                        "Content-Disposition".into(),
                        "attachment; filename=\"Boxing%20Zero.zip\"; \
                         filename*=UTF-8''Boxing%20Zero.zip"
                            .into(),
                    ),
                ],
                ..Default::default()
            },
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

    for (app, folder) in [("romm:90", "Boxing Turbo"), ("romm:91", "Boxing Zero")] {
        let outcome = store
            .install(app, &InstallRequest::default(), OpContext::detached())
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::Done);
        let owned = roms_root.join("snes").join(folder);
        let game = owned.join(format!("{folder}.sfc"));
        assert_eq!(std::fs::read(&game).unwrap(), PAYLOAD, "{app}");
        assert_eq!(
            std::fs::read(owned.join("soundtrack/01 Title.mp3")).unwrap(),
            b"MP3"
        );
        let entries = store.romm.catalog.read().entries.clone();
        let entry = entries.iter().find(|e| e.app_name == app).unwrap();
        assert!(entry.path.starts_with(&owned), "{app}: {:?}", entry.path);
        assert_ne!(entry.path, owned, "{app} must launch a file");
        assert_eq!(
            entry.romm.as_ref().and_then(|m| m.owned_dir.clone()),
            Some(owned.clone())
        );
    }
    let leftovers: Vec<_> = std::fs::read_dir(roms_root.join("snes"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 2, "no stray files: {leftovers:?}");
}
