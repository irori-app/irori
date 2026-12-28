//! ROMs RomM keeps in a folder. The catalog lists them as one file named
//! after the folder, with the flags RomM really sends (`has_nested_single_file`
//! true, `has_multiple_files` false, even with a `soundtrack/` subfolder).
//! RomM serves one file as is and several as a ZIP; the install must end with
//! a launchable, correctly named file either way, also when
//! `GET /api/roms/{id}` fails.

use std::path::Path;
use std::sync::Arc;

use irori_core::{EventBus, InstallRequest, Outcome, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use irori_settings_schema::{AppSettings, OpContext};
use parking_lot::RwLock;
use serde_json::json;

use super::state::RommConnectInput;
use crate::EmulationStore;

const TOKEN: &str = "rmm_nested_file_token";
const PAYLOAD: &[u8] = b"NESTED_SINGLE_FILE_ROM_BYTES";

fn rom_json(platform_id: u64, slug: &str, id: u64, folder: &str) -> serde_json::Value {
    json!({
        "id": id,
        "platform_id": platform_id,
        "platform_slug": slug,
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

async fn connected_store(dir: &Path, roms_root: &Path, server: &TestServer) -> Arc<EmulationStore> {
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
    store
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
                    rom_json(1, "snes", 80, "Kart Racer"),
                    rom_json(1, "snes", 81, "Kart Racer v1.2"),
                    rom_json(1, "snes", 82, "Kart Racer World")
                ],
                "total": 3,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/80" => Resp::json(json!({
                "id": 80,
                "fs_path": "roms/snes",
                "fs_name": "Kart Racer",
                "files": [{
                    "id": 800,
                    "rom_id": 80,
                    "file_name": "Kart Racer.sfc",
                    "file_path": "roms/snes/Kart Racer",
                    "file_size_bytes": PAYLOAD.len() as u64
                }]
            })),
            "/api/roms/81" => Resp::json(json!({
                "id": 81,
                "fs_path": "roms/snes",
                "fs_name": "Kart Racer v1.2",
                "files": [{
                    "id": 810,
                    "rom_id": 81,
                    "file_name": "Kart Racer v1.2.smc",
                    "file_path": "roms/snes/Kart Racer v1.2",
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

    let store = connected_store(&dir, &roms_root, &server).await;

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

/// One file of a folder ROM as RomM 5.5 lists it: `file_path` is the folder
/// holding the file, from the library root, without the file's name.
fn file_json(id: u64, dir: &str, name: &str, body: &[u8]) -> serde_json::Value {
    let category = match dir.rsplit('/').next() {
        Some("screenshots") => json!("screenshot"),
        Some("soundtrack") => json!("soundtrack"),
        Some("update") => json!("update"),
        Some("dlc") => json!("dlc"),
        Some("notes") => json!(null),
        _ => json!("game"),
    };
    json!({
        "category": category,
        "id": id,
        "file_name": name,
        "file_path": dir,
        "full_path": format!("{dir}/{name}"),
        "file_size_bytes": body.len() as u64
    })
}

/// Folder ROMs holding more than one file, shaped like real RomM 5.5 answers:
/// each lands in its own folder and launches the game itself, from the file
/// list (without screenshots and soundtracks, with updates and DLC) or, when
/// that request fails, from the ZIP.
#[tokio::test]
async fn folder_rom_with_several_files_installs_into_its_own_folder() {
    const WBFS: &[u8] = b"WBFS_GAME_BYTES";
    let dir = crate::tests::test_dir("romm-folder-rom-several-files");
    let roms_root = dir.join("roms");
    std::fs::create_dir_all(&roms_root).unwrap();
    let kart_zip = zip_bytes(&[
        ("screenshots/Art.webp", b"WEBP"),
        ("Kart Zip.nup", PAYLOAD),
        ("Kart Zip.m3u", b"Kart Zip.nup"),
    ]);
    let boxing_zip = zip_bytes(&[
        ("soundtrack/01. Title.mp3", b"MP3"),
        ("Boxing Zip.wbfs", WBFS),
        ("Boxing Zip.m3u", b"Boxing Zip.wbfs"),
    ]);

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
        let zip = |body: &[u8], name: &str| Resp {
            status: 200,
            body: body.to_vec(),
            headers: vec![(
                "Content-Disposition".into(),
                format!("attachment; filename=\"{name}.zip\"; filename*=UTF-8''{name}.zip"),
            )],
            ..Default::default()
        };
        let list = |items: Vec<serde_json::Value>| {
            Resp::json(json!({
                "total": items.len(), "items": items, "limit": 200, "offset": 0
            }))
        };
        let detail = |id: u64, fs_path: &str, name: &str, files: Vec<serde_json::Value>| {
            Resp::json(json!({
                "id": id, "fs_path": fs_path, "fs_name": name, "files": files
            }))
        };
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "mac"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "switch-2", "fs_slug": "switch-2", "name": "Nintendo Switch 2", "rom_count": 3},
                {"id": 2, "slug": "wii", "fs_slug": "wii", "name": "Wii", "rom_count": 2},
                {"id": 3, "slug": "psx", "fs_slug": "psx", "name": "PlayStation", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?platform_id=1") => list(vec![
                rom_json(1, "switch-2", 90, "Kart World"),
                rom_json(1, "switch-2", 91, "Kart Zip"),
                rom_json(1, "switch-2", 95, "zany kart"),
            ]),
            p if p.starts_with("/api/roms?platform_id=2") => list(vec![
                rom_json(2, "wii", 92, "Boxing!!"),
                rom_json(2, "wii", 93, "Boxing Zip"),
            ]),
            p if p.starts_with("/api/roms?platform_id=3") => {
                let mut rom = rom_json(3, "psx", 94, "Quest");
                rom["has_nested_single_file"] = json!(false);
                rom["has_multiple_files"] = json!(true);
                list(vec![rom])
            }
            "/api/roms/90" => detail(
                90,
                "roms/switch-2",
                "Kart World",
                vec![
                    file_json(
                        900,
                        "roms/switch-2/Kart World/screenshots",
                        "Art.webp",
                        b"WEBP",
                    ),
                    file_json(901, "roms/switch-2/Kart World", "Kart World.nup", PAYLOAD),
                ],
            ),
            "/api/roms/92" => detail(
                92,
                "roms/wii",
                "Boxing!!",
                vec![
                    file_json(920, "roms/wii/Boxing!!/soundtrack", "01. Title.mp3", b"MP3"),
                    file_json(
                        921,
                        "roms/wii/Boxing!!/soundtrack",
                        "25. Fight.flac",
                        b"FLAC",
                    ),
                    file_json(922, "roms/wii/Boxing!!", "Boxing!!.wbfs", WBFS),
                ],
            ),
            "/api/roms/94" => detail(
                94,
                "roms/psx",
                "Quest",
                vec![
                    file_json(940, "roms/psx/Quest", "Quest (Disc 1).chd", b"MComprHD1"),
                    file_json(941, "roms/psx/Quest", "Quest (Disc 2).chd", b"MComprHD2"),
                ],
            ),
            "/api/roms/95" => detail(
                95,
                "roms/switch-2",
                "zany kart",
                vec![
                    file_json(950, "roms/switch-2/zany kart/dlc", "Pass.nsp", b"DLC"),
                    file_json(951, "roms/switch-2/zany kart/update", "v2.nsp", b"UPD"),
                    file_json(952, "roms/switch-2/zany kart/notes", "Read.txt", b"TXT"),
                    file_json(953, "roms/switch-2/zany kart", "zany kart.nsp", PAYLOAD),
                ],
            ),
            "/api/roms/91" | "/api/roms/93" => Resp::status(502),
            "/api/roms/91/content/Kart%20Zip" => zip(&kart_zip, "Kart%20Zip"),
            "/api/roms/93/content/Boxing%20Zip" => zip(&boxing_zip, "Boxing%20Zip"),
            p if p.starts_with("/api/roms/950/files/") => octets(b"DLC"),
            p if p.starts_with("/api/roms/951/files/") => octets(b"UPD"),
            p if p.starts_with("/api/roms/952/files/") => octets(b"TXT"),
            p if p.starts_with("/api/roms/953/files/") => octets(PAYLOAD),
            p if p.starts_with("/api/roms/901/files/") => octets(PAYLOAD),
            p if p.starts_with("/api/roms/922/files/") => octets(WBFS),
            p if p.starts_with("/api/roms/940/files/") => octets(b"MComprHD1"),
            p if p.starts_with("/api/roms/941/files/") => octets(b"MComprHD2"),
            _ => Resp::status(404),
        }
    });
    let store = connected_store(&dir, &roms_root, &server).await;

    let cases: [(&str, &str, &str, &[&str]); 6] = [
        ("romm:90", "switch2/Kart World", "Kart World.nup", &[]),
        (
            "romm:95",
            "switch2/zany kart",
            "zany kart.nsp",
            &["dlc/Pass.nsp", "update/v2.nsp", "notes/Read.txt"],
        ),
        (
            "romm:91",
            "switch2/Kart Zip",
            "Kart Zip.nup",
            &["screenshots/Art.webp"],
        ),
        ("romm:92", "wii/Boxing!!", "Boxing!!.wbfs", &[]),
        (
            "romm:93",
            "wii/Boxing Zip",
            "Boxing Zip.wbfs",
            &["soundtrack/01. Title.mp3"],
        ),
        (
            "romm:94",
            "psx/Quest",
            "*.m3u",
            &["Quest (Disc 1).chd", "Quest (Disc 2).chd"],
        ),
    ];
    let mut problems = Vec::new();
    for (app, folder, launch, extras) in cases {
        let outcome = store
            .install(app, &InstallRequest::default(), OpContext::detached())
            .await;
        if !matches!(outcome, Ok(Outcome::Done)) {
            problems.push(format!("{app}: {outcome:?}"));
            continue;
        }
        let owned = roms_root.join(folder);
        let entry = store.entry(app).unwrap();
        // Irori names the playlist of a multi-disc game itself.
        let launches = if launch == "*.m3u" {
            entry.discs.len() == 2 && entry.path.extension().is_some_and(|e| e == "m3u")
        } else {
            entry.path == owned.join(launch)
        };
        if !launches || !entry.path.is_file() {
            problems.push(format!("{app} launches {:?}", entry.path));
        }
        for file in extras {
            if !owned.join(file).is_file() {
                problems.push(format!("{app} misses {file}"));
            }
        }
        if entry.romm.unwrap().owned_dir != Some(owned) {
            problems.push(format!("{app} has the wrong owned folder"));
        }
    }
    for extra in ["switch2/Kart World/screenshots", "wii/Boxing!!/soundtrack"] {
        if roms_root.join(extra).exists() {
            problems.push(format!("{extra} was downloaded"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
    for (system, count) in [("switch2", 3), ("wii", 2), ("psx", 1)] {
        let left = std::fs::read_dir(roms_root.join(system)).unwrap().count();
        assert_eq!(left, count, "no stray files in {system}");
    }
}
