//! Games removed from the RomM library: what the removed-games list shows,
//! naming exclusions saved before Irori kept the entry, and restoring them.

use std::sync::Arc;

use irori_core::{AppSettings, EventBus, RemoveArgs, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use parking_lot::RwLock;
use serde_json::json;

use super::state::{RommCatalogFile, RommConnectInput, RommExcludedGame};
use crate::EmulationStore;

const TOKEN: &str = "rmm_removed_games_token";

fn start_server() -> TestServer {
    TestServer::start(|req| {
        if req.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "alice"})),
            "/api/platforms" => Resp::json(json!([
                {"id": 1, "slug": "snes", "fs_slug": "snes", "name": "SNES", "rom_count": 2},
                {"id": 2, "slug": "gba", "fs_slug": "gba", "name": "Game Boy Advance", "rom_count": 1}
            ])),
            p if p.starts_with("/api/roms?") && p.contains("platform_ids=2") => Resp::json(json!({
                "items": [
                    {"id": 201, "platform_id": 2, "name": "Golden Sun", "fs_name": "gs.gba"}
                ],
                "total": 1, "limit": 200, "offset": 0
            })),
            p if p.starts_with("/api/roms?") => Resp::json(json!({
                "items": [
                    {"id": 101, "platform_id": 1, "name": "Chrono Trigger", "fs_name": "ct.sfc"},
                    {"id": 102, "platform_id": 1, "name": "Earthbound", "fs_name": "eb.sfc"}
                ],
                "total": 2, "limit": 200, "offset": 0
            })),
            _ => Resp::status(404),
        }
    })
}

async fn connected_store(name: &str, server: &TestServer) -> Arc<EmulationStore> {
    let dir = crate::tests::test_dir(name);
    let settings = Arc::new(RwLock::new(AppSettings {
        romm: true,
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
    store
}

async fn remove_from_library(store: &EmulationStore, app_name: &str) {
    store
        .uninstall(
            app_name,
            RemoveArgs {
                delete_files: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
}

fn named(rom_id: u64, title: &str, platform: &str) -> RommExcludedGame {
    RommExcludedGame {
        rom_id,
        title: Some(title.into()),
        platform_name: Some(platform.into()),
    }
}

#[tokio::test]
async fn removed_games_keep_title_and_platform_until_restored() {
    let server = start_server();
    let store = connected_store("romm-removed-games-list", &server).await;
    store.sync_romm().await.unwrap();

    remove_from_library(&store, "romm:201").await;
    remove_from_library(&store, "romm:102").await;

    // Sorted by platform, then title; a sync must not bring them back.
    store.sync_romm().await.unwrap();
    assert!(store.game("romm:102").is_none());
    assert_eq!(
        store.romm_excluded_games(),
        vec![
            named(201, "Golden Sun", "Game Boy Advance"),
            named(102, "Earthbound", "SNES"),
        ]
    );
    assert_eq!(store.romm_status().excluded_count, 2);

    assert_eq!(store.restore_romm_excluded().await.unwrap(), 2);
    assert!(store.romm_excluded_games().is_empty());
    store.sync_romm().await.unwrap();
    assert!(store.game("romm:102").is_some());
    assert!(store.game("romm:201").is_some());
}

#[tokio::test]
async fn sync_names_removed_games_saved_only_by_id() {
    let server = start_server();
    let store = connected_store("romm-removed-games-legacy", &server).await;
    store.sync_romm().await.unwrap();

    // A catalog written before `excludedEntries` existed: 102 and 999 were
    // removed and only their IDs were saved. 999 is no longer on the server.
    {
        let mut catalog = store.romm.catalog.write();
        catalog
            .entries
            .retain(|e| e.romm.as_ref().is_some_and(|m| m.rom_id != 102));
        catalog.excluded_ids.extend([102, 999]);
    }
    let unknown = |rom_id| RommExcludedGame {
        rom_id,
        ..Default::default()
    };
    assert_eq!(
        store.romm_excluded_games(),
        vec![unknown(102), unknown(999)]
    );

    store.sync_romm().await.unwrap();
    assert!(store.game("romm:102").is_none(), "still excluded");
    assert_eq!(
        store.romm_excluded_games(),
        vec![named(102, "Earthbound", "SNES"), unknown(999)]
    );

    // A second sync does not keep a second copy.
    store.sync_romm().await.unwrap();
    assert_eq!(store.romm.catalog.read().excluded_entries.len(), 1);
}

#[test]
fn catalog_saved_before_removed_entries_still_loads() {
    let catalog: RommCatalogFile =
        serde_json::from_str(r#"{"platforms":[],"entries":[],"excludedIds":[5,9]}"#).unwrap();
    assert_eq!(catalog.excluded_ids.into_iter().collect::<Vec<_>>(), [5, 9]);
    assert!(catalog.excluded_entries.is_empty());

    let empty = serde_json::to_value(RommCatalogFile::default()).unwrap();
    assert!(
        empty.get("excludedEntries").is_none(),
        "an empty list is not written, keeping romm.json unchanged for users who never remove games"
    );
}
