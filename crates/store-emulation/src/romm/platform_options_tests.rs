//! Per-platform RomM download options: the platform folder (persistence
//! across syncs, the default offered to install dialogs, where downloads
//! land) and unpacking of single `.zip` ROMs.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{
    EventBus, InstallInfoQuery, InstallPlatform, InstallRequest, Outcome, RemoveArgs, Store as _,
};
use irori_depot::test_server::{Resp, TestServer};
use irori_settings_schema::{AppSettings, OpContext};
use parking_lot::RwLock;
use serde_json::json;

use super::install::{download_dirs, is_zip_rom};
use super::state::RommConnectInput;
use crate::EmulationStore;

const TOKEN: &str = "rmm_platform_folder_token";
const PAYLOAD: &[u8] = b"PLATFORM_FOLDER_ROM_BYTES";

#[test]
fn download_dirs_use_platform_folder_as_is_and_global_with_system() {
    let global = PathBuf::from("/roms/romm");
    let platform = PathBuf::from("/games/ps4");

    let (root, dest) = download_dirs(
        Path::new(""),
        Some(platform.clone()),
        || global.clone(),
        "ps4",
    );
    assert_eq!((root, dest), (platform.clone(), platform.clone()));

    let trailing = PathBuf::from("/games/ps4/");
    let (_, dest) = download_dirs(&trailing, Some(platform.clone()), || global.clone(), "ps4");
    assert_eq!(
        dest, platform,
        "a trailing separator still targets the platform folder"
    );

    let other = PathBuf::from("/mnt/sd");
    let (root, dest) = download_dirs(&other, Some(platform), || global.clone(), "ps4");
    assert_eq!((root, dest), (other.clone(), other.join("ps4")));

    let (root, dest) = download_dirs(Path::new(""), None, || global.clone(), "snes");
    assert_eq!((root, dest), (global.clone(), global.join("snes")));

    #[cfg(windows)]
    {
        let win_platform = PathBuf::from(r"D:\Games\PS4");
        let win_lower = PathBuf::from(r"d:\games\ps4\");
        let (_, dest) = download_dirs(
            &win_lower,
            Some(win_platform.clone()),
            || global.clone(),
            "ps4",
        );
        assert_eq!(dest, win_platform);
    }
}

#[test]
fn is_zip_rom_accepts_plain_dotted_and_filename_fallback() {
    assert!(is_zip_rom("zip", "Chrono.zip"));
    assert!(is_zip_rom(".zip", "Chrono.zip"));
    assert!(is_zip_rom("ZIP", "Chrono.ZIP"));
    assert!(is_zip_rom("", "Chrono.zip"));
    assert!(!is_zip_rom("sfc", "Chrono.zip"));
    assert!(!is_zip_rom("", "Chrono.sfc"));
    assert!(!is_zip_rom("", "zip"));
}

#[tokio::test]
async fn platform_folder_persists_is_offered_and_receives_downloads() {
    let dir = crate::tests::test_dir("romm-platform-folder");
    let global = dir.join("global");
    let platform_folder = dir.join("snes-games");
    std::fs::create_dir_all(&platform_folder).unwrap();

    let server = TestServer::start(|req| {
        if req.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?") => Resp::json(json!({
                "items": [{
                    "id": 7,
                    "platform_id": 1,
                    "name": "Earthbound",
                    "fs_name": "Earthbound.sfc",
                    "fs_size_bytes": PAYLOAD.len() as u64
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/7/content/Earthbound.sfc" => Resp {
                status: 200,
                body: PAYLOAD.to_vec(),
                headers: vec![("Content-Type".into(), "application/octet-stream".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });

    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        romm_download_folder: global.display().to_string(),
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

    // Blank input clears the folder instead of saving whitespace.
    let mut platforms = store.romm_status().platforms;
    platforms[0].download_folder = Some("   ".into());
    store.update_romm_platforms(platforms).await.unwrap();
    assert_eq!(store.romm_status().platforms[0].download_folder, None);

    let mut platforms = store.romm_status().platforms;
    platforms[0].download_folder = Some(format!("  {}  ", platform_folder.display()));
    store.update_romm_platforms(platforms).await.unwrap();
    store.sync_romm().await.unwrap();
    assert_eq!(
        store.romm_status().platforms[0].download_folder,
        Some(platform_folder.display().to_string()),
        "sync must keep the platform folder"
    );

    let info = store
        .install_info(
            "romm:7",
            InstallPlatform::Linux,
            &InstallInfoQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        info.default_install_dir.as_deref(),
        Some(platform_folder.as_path())
    );

    let request = InstallRequest {
        path: platform_folder.clone(),
        ..Default::default()
    };
    let outcome = store
        .install("romm:7", &request, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let downloaded = platform_folder.join("Earthbound.sfc");
    assert_eq!(std::fs::read(&downloaded).unwrap(), PAYLOAD);
    assert!(
        !platform_folder.join("snes").exists(),
        "no system subfolder"
    );
    assert!(!global.exists(), "the global folder is untouched");

    store
        .uninstall(
            "romm:7",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!downloaded.exists(), "uninstall removes the download");
    assert!(
        platform_folder.is_dir(),
        "uninstall keeps the platform folder"
    );
}

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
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

/// A connected store whose only platform (SNES, id 1) serves ROM 9,
/// `Chrono.zip`, with `archive` as its content.
async fn zip_store(name: &str, archive: Vec<u8>) -> (Arc<EmulationStore>, PathBuf, TestServer) {
    let dir = crate::tests::test_dir(name);
    let folder = dir.join("snes");
    std::fs::create_dir_all(&folder).unwrap();
    let size = archive.len() as u64;
    let server = TestServer::start(move |req| {
        if req.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?") => Resp::json(json!({
                "items": [{
                    "id": 9,
                    "platform_id": 1,
                    "name": "Chrono Trigger",
                    "fs_name": "Chrono.zip",
                    "fs_extension": "zip",
                    "fs_size_bytes": size
                }],
                "total": 1,
                "limit": 200,
                "offset": 0
            })),
            "/api/roms/9/content/Chrono.zip" => Resp {
                status: 200,
                body: archive.clone(),
                headers: vec![("Content-Type".into(), "application/zip".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        romm_download_folder: dir.join("global").display().to_string(),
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
    (store, folder, server)
}

async fn set_snes_options(store: &EmulationStore, folder: &Path, auto_extract: bool) {
    let mut platforms = store.romm_status().platforms;
    platforms[0].download_folder = Some(folder.display().to_string());
    platforms[0].auto_extract = auto_extract;
    store.update_romm_platforms(platforms).await.unwrap();
}

fn install_into(folder: &Path) -> InstallRequest {
    InstallRequest {
        path: folder.to_path_buf(),
        ..Default::default()
    }
}

#[tokio::test]
async fn auto_extract_unpacks_single_zip_into_game_folder() {
    let archive = zip_bytes(&[("Chrono Trigger (USA).sfc", PAYLOAD)]);
    let (store, folder, _server) = zip_store("romm-auto-extract-on", archive).await;
    set_snes_options(&store, &folder, true).await;
    store.sync_romm().await.unwrap();
    assert!(
        store.romm_status().platforms[0].auto_extract,
        "sync keeps the option"
    );

    let outcome = store
        .install("romm:9", &install_into(&folder), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let game_dir = folder.join("Chrono");
    let rom = game_dir.join("Chrono Trigger (USA).sfc");
    assert_eq!(std::fs::read(&rom).unwrap(), PAYLOAD);
    assert!(
        !folder.join("Chrono.zip").exists(),
        "the archive is not kept"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, vec![std::ffi::OsString::from("Chrono")]);
    let entry = store.entry("romm:9").unwrap();
    assert_eq!(entry.path, rom, "the unpacked ROM is what launches");

    store
        .uninstall(
            "romm:9",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!game_dir.exists(), "uninstall removes the unpacked folder");
    assert!(folder.is_dir());
}

#[tokio::test]
async fn zip_stays_packed_when_auto_extract_is_off() {
    let archive = zip_bytes(&[("Chrono Trigger (USA).sfc", PAYLOAD)]);
    let (store, folder, _server) = zip_store("romm-auto-extract-off", archive.clone()).await;
    set_snes_options(&store, &folder, false).await;

    store
        .install("romm:9", &install_into(&folder), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(std::fs::read(folder.join("Chrono.zip")).unwrap(), archive);
    assert!(!folder.join("Chrono").exists());
}

#[tokio::test]
async fn auto_extract_rejects_unsafe_zip_without_leftovers() {
    let archive = zip_bytes(&[("../escape.sfc", PAYLOAD)]);
    let (store, folder, _server) = zip_store("romm-auto-extract-unsafe", archive).await;
    set_snes_options(&store, &folder, true).await;

    let result = store
        .install("romm:9", &install_into(&folder), OpContext::detached())
        .await;
    assert!(
        result.is_err(),
        "a path-traversal entry must fail the install"
    );
    assert!(!folder.parent().unwrap().join("escape.sfc").exists());
    let leftovers: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
    assert!(
        leftovers.is_empty(),
        "no archive or staging left: {leftovers:?}"
    );
    assert!(!store.entry("romm:9").unwrap().romm.unwrap().installed);
}
