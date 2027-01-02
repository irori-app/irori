//! RomM's Windows platform: its games are handed over as PC games instead of
//! ROMs, and always arrive unpacked in a new folder of their own.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_core::{EventBus, Store as _};
use irori_romm_api::Platform;
use irori_settings_schema::{AppSettings, OpContext};
use irori_test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::state::RommConnectInput;
use super::{PC_TARGET, map_platform};
use crate::EmulationStore;

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut cursor);
    for (name, bytes) in entries {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    cursor.into_inner()
}

fn file(id: u64, dir: &str, name: &str, category: &str) -> serde_json::Value {
    json!({"id": id, "file_name": name, "file_path": dir, "file_size_bytes": 3, "category": category})
}

fn respond(path: &str) -> Resp {
    let bytes = |body: Vec<u8>| Resp {
        status: 200,
        body,
        headers: vec![("Content-Type".into(), "application/octet-stream".into())],
        ..Default::default()
    };
    match path {
        "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
        "/api/platforms" => Resp::json(json!([
            {"id": 1, "slug": "win", "fs_slug": "pc", "igdb_slug": "win",
             "name": "PC (Microsoft Windows)", "rom_count": 7},
            {"id": 2, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 0}
        ])),
        p if p.starts_with("/api/roms?") && p.contains("platform_ids=1") => Resp::json(json!({
            "items": [
                {"id": 1, "platform_id": 1, "name": "Zipped", "fs_name": "Zipped.zip", "fs_size_bytes": 50},
                {"id": 2, "platform_id": 1, "name": "Folder", "fs_name": "Folder", "fs_path": "roms/pc"},
                {"id": 3, "platform_id": 1, "name": "On a disc", "is_physical": true},
                {"id": 4, "platform_id": 1, "name": "On Steam", "is_metadata_only": true},
                {"id": 5, "platform_id": 1, "name": "Extras", "fs_name": "Extras", "fs_path": "roms/pc"},
                {"id": 6, "platform_id": 1, "name": "Rar", "fs_name": "Rar.rar"},
                {"id": 7, "platform_id": 1, "name": "Single", "fs_name": "Single.exe"}
            ],
            "total": 7, "limit": 200, "offset": 0
        })),
        p if p.starts_with("/api/roms?") => {
            Resp::json(json!({"items": [], "total": 0, "limit": 200, "offset": 0}))
        }
        "/api/roms/2" => Resp::json(json!({
            "id": 2, "fs_name": "Folder", "fs_path": "roms/pc",
            "files": [
                file(21, "roms/pc/Folder", "Game.exe", "game"),
                file(22, "roms/pc/Folder/manual", "index.html", "manual")
            ]
        })),
        "/api/roms/5" => Resp::json(json!({
            "id": 5, "fs_name": "Extras", "fs_path": "roms/pc",
            "files": [
                file(51, "roms/pc/Extras", "Extras.zip", "game"),
                file(52, "roms/pc/Extras/screenshots", "1.png", "screenshot")
            ]
        })),
        "/api/roms/21/files/content/Game.exe" => bytes(b"exe".to_vec()),
        "/api/roms/22/files/content/index.html" => bytes(b"doc".to_vec()),
        "/api/roms/51/files/content/Extras.zip" => bytes(zip_bytes(&[("Extras.exe", b"exe")])),
        "/api/roms/52/files/content/1.png" => bytes(b"png".to_vec()),
        "/api/roms/1/content/Zipped.zip" => bytes(zip_bytes(&[
            ("Zipped v1/Zipped.exe", b"exe"),
            ("Zipped v1/data/a.pak", b"pak"),
        ])),
        "/api/roms/7/content/Single.exe" => bytes(b"MZ".to_vec()),
        _ => Resp::status(404),
    }
}

struct Fixture {
    store: Arc<EmulationStore>,
    settings: Arc<RwLock<AppSettings>>,
    base: PathBuf,
    _server: TestServer,
}

async fn fixture(name: &str) -> Fixture {
    let dir = crate::tests::test_dir(name);
    let server = TestServer::start(|req| respond(&req.path));
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
        ..Default::default()
    }));
    let current = settings.clone();
    let store = EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || Arc::new(current.read().clone())),
        dir.join("config"),
        dir.join("cache"),
    );
    assert_eq!(store.romm_pc_games(), None, "unknown until loaded");
    store.init().await.unwrap();
    store
        .connect_romm(RommConnectInput {
            server_url: server.base(),
            api_token: "token".into(),
            pinned_cert_sha256: None,
            allow_insecure_remote: false,
        })
        .await
        .unwrap();
    store.sync_romm().await.unwrap();
    Fixture {
        store,
        settings,
        base: dir.join("games"),
        _server: server,
    }
}

impl Fixture {
    fn listed(&self) -> Vec<String> {
        let games = self.store.romm_pc_games().unwrap();
        games.into_iter().map(|g| g.app_name).collect()
    }

    async fn download(&self, app_name: &str) -> anyhow::Result<Option<PathBuf>> {
        self.store
            .download_romm_pc_game(app_name, &self.base, &OpContext::detached())
            .await
    }

    fn base_entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.base)
            .map(|dir| {
                dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

#[test]
fn windows_is_pc_and_older_windows_stay_emulated() {
    let map = |slug: &str| {
        map_platform(&Platform {
            slug: slug.into(),
            ..Default::default()
        })
    };
    for slug in ["win", "windows", "pc", "PC (Microsoft Windows)"] {
        assert_eq!(map(slug).as_deref(), Some(PC_TARGET), "{slug}");
    }
    assert_eq!(map("win3x").as_deref(), Some("win3x"));
    assert_eq!(map("win9x").as_deref(), Some("win9x"));
    assert_eq!(map("dos").as_deref(), Some("dos"));
}

#[tokio::test]
async fn windows_games_are_listed_as_pc_games_and_not_as_roms() {
    let f = fixture("romm-pc-list").await;
    assert!(f.store.games().is_empty(), "no PC game among the ROMs");
    let mut listed = f.listed();
    listed.sort();
    assert_eq!(listed, ["romm:1", "romm:2", "romm:5", "romm:6", "romm:7"]);

    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    f.store.set_romm_pc_listener(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }));
    f.store.exclude_romm_game("romm:7").await.unwrap();
    assert!(calls.load(Ordering::SeqCst) > 0, "the library is told");
    assert!(!f.listed().contains(&"romm:7".to_string()));
    f.store.sync_romm().await.unwrap();
    assert!(!f.listed().contains(&"romm:7".to_string()));
    assert!(f.store.restore_romm_excluded_game(7).await.unwrap());
    assert!(f.listed().contains(&"romm:7".to_string()));

    f.settings.write().romm = false;
    assert!(f.listed().is_empty(), "RomM turned off");
}

#[tokio::test]
async fn a_platform_mapped_to_a_system_keeps_its_games_as_roms() {
    let f = fixture("romm-pc-remap").await;
    let mut platforms = f.store.romm_status().platforms;
    for p in platforms.iter_mut().filter(|p| p.platform_id == 1) {
        p.system_id = Some("dos".into());
    }
    f.store.update_romm_platforms(platforms).await.unwrap();
    assert!(f.listed().is_empty());
    assert_eq!(f.store.games().len(), 5);
}

#[tokio::test]
async fn an_archive_is_unpacked_without_its_wrapper_folder() {
    let f = fixture("romm-pc-zip").await;
    let info = f.store.romm_pc_install_info("romm:1").unwrap();
    assert_eq!((info.download_size, info.disk_size), (50, 100));
    // Another store's copy of the same game.
    let other = f.base.join("Zipped");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("save.dat"), b"mine").unwrap();

    let dir = f.download("romm:1").await.unwrap().unwrap();
    assert_eq!(dir, f.base.join("Zipped (2)"));
    assert!(dir.join("Zipped.exe").is_file());
    assert!(dir.join("data/a.pak").is_file());
    assert_eq!(std::fs::read(other.join("save.dat")).unwrap(), b"mine");
    assert_eq!(f.base_entries(), ["Zipped", "Zipped (2)"], "no leftovers");
}

#[tokio::test]
async fn a_folder_game_keeps_every_file() {
    let f = fixture("romm-pc-folder").await;
    let dir = f.download("romm:2").await.unwrap().unwrap();
    assert!(dir.join("Game.exe").is_file());
    assert!(dir.join("manual/index.html").is_file());
}

#[tokio::test]
async fn an_archive_beside_extras_is_unpacked_too() {
    let f = fixture("romm-pc-extras").await;
    let dir = f.download("romm:5").await.unwrap().unwrap();
    assert!(dir.join("Extras.exe").is_file());
    assert!(dir.join("screenshots/1.png").is_file());
    assert!(!dir.join("Extras.zip").exists());
}

#[tokio::test]
async fn a_lone_program_gets_its_own_folder_and_rar_is_refused_up_front() {
    let f = fixture("romm-pc-single").await;
    let dir = f.download("romm:7").await.unwrap().unwrap();
    assert_eq!(dir, f.base.join("Single"));
    assert!(dir.join("Single.exe").is_file());
    let err = f.download("romm:6").await.unwrap_err();
    assert!(format!("{err:#}").contains(".rar"), "{err:#}");
    assert_eq!(f.base_entries(), ["Single"]);
}
