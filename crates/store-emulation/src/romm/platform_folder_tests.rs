//! Per-platform RomM download folders: persistence across syncs, the
//! default offered to install dialogs, and where downloads land.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{AppSettings, EventBus, InstallInfoQuery, InstallPlatform, InstallRequest};
use irori_core::{OpContext, Outcome, RemoveArgs, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::install::download_dirs;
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
