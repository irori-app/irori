use super::*;
use crate::{LibrarySnapshot, UserData};
use irori_core::{GameInfo, Runner};
use irori_extensions::ExtensionManifest;
use serde_json::json;

#[test]
fn explicit_grants_only_and_safe_mode_create_no_queue_without_listeners() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let id = GameId::new(Runner::Steam, "42");
    emit(&b, &id, Change::Started);
    assert!(b.extension::<Mutex<Inbox>>().is_none());
    let mut manifest: ExtensionManifest = serde_json::from_value(json!({
        "id":"community.sessions","name":"Test","version":"1.0.0",
        "api_version":"1","manifest_version":1,"entry":"index.js",
        "permissions":{"library_read":true,"game_events":true}
    }))
    .unwrap();
    let slot = irori_extensions::DEFAULT_SLOT_ID;
    b.ext_host
        .register_extension(slot, manifest.clone(), String::new());
    assert!(b.ext_host.game_event_subscribers("game.started").is_empty());
    manifest.events = serde_json::from_value(json!(["game.started"])).unwrap();
    manifest.permissions.game_events = false;
    b.ext_host
        .register_extension(slot, manifest.clone(), String::new());
    assert!(b.ext_host.game_event_subscribers("game.started").is_empty());
    manifest.permissions.game_events = true;
    b.ext_host.register_extension(slot, manifest, String::new());
    assert_eq!(b.ext_host.game_event_subscribers("game.started").len(), 1);
    assert!(b.ext_host.game_event_subscribers("game.exited").is_empty());
    assert!(b.ext_host.game_event_subscribers("ui.slot").is_empty());
    b.ext_host.set_suppressed(true);
    assert!(b.ext_host.game_event_subscribers("game.started").is_empty());
    emit(&b, &id, Change::Started);
    assert!(b.extension::<Mutex<Inbox>>().is_none());
    assert!(!b.ext_host.has_active_workers());
}

#[test]
fn event_visibility_is_by_id_and_hidden_or_path_ids_never_cross_the_bridge() {
    let entries = ["42", "43", "/tmp/name", "C:\\Games"]
        .into_iter()
        .map(|app| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Steam),
                    app_name: app.into(),
                    title: app.into(),
                    is_dlc: app == "43",
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let library = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries,
            ..Default::default()
        },
        Default::default(),
    );
    let mut user = UserData::default();
    let id = GameId::new(Runner::Steam, "42");
    assert!(shareable(&id, &library, &user));
    user.hidden.insert(id.key());
    for app in ["42", "43", "/tmp/name", "C:\\Games", "missing"] {
        assert!(!shareable(
            &GameId::new(Runner::Steam, app),
            &library,
            &user
        ));
    }
}
