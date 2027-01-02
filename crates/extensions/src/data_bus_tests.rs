use super::*;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

fn sample_specs() -> Vec<PublishedDataKeySpec> {
    vec![
        PublishedDataKeySpec {
            key: "summary".into(),
            scope: DataScope::Global,
            value_type: DataValueType::String,
            expose: true,
            sync: true,
            enum_values: vec![],
        },
        PublishedDataKeySpec {
            key: "score".into(),
            scope: DataScope::Game,
            value_type: DataValueType::Number,
            expose: true,
            sync: true,
            enum_values: vec![],
        },
        PublishedDataKeySpec {
            key: "private_note".into(),
            scope: DataScope::Global,
            value_type: DataValueType::String,
            expose: false,
            sync: false,
            enum_values: vec![],
        },
        PublishedDataKeySpec {
            key: "featured".into(),
            scope: DataScope::Global,
            value_type: DataValueType::List,
            expose: true,
            sync: false,
            enum_values: vec![],
        },
    ]
}

#[test]
fn data_bus_zero_wake_persistence_noop_epoch_and_caps() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let store = PublishedDataStore::new(Arc::clone(&layout));
    let specs = sample_specs();
    store.register_specs("ext.pub", "1.4.0", &specs);
    assert_eq!(store.version_of("ext.pub").as_deref(), Some("1.4.0"));

    let notifications = Arc::new(AtomicUsize::new(0));
    let n_cb = Arc::clone(&notifications);
    store.set_on_change(Arc::new(move |_| {
        n_cb.fetch_add(1, Ordering::Relaxed);
    }));

    assert_eq!(store.epoch(), 0);
    assert!(
        store
            .set_global("ext.pub", &specs, "summary", json!("ready"))
            .unwrap()
    );
    assert_eq!(store.epoch(), 1);
    assert_eq!(notifications.load(Ordering::Relaxed), 1);

    // No-op write MUST NOT bump epoch or emit change notification.
    assert!(
        !store
            .set_global("ext.pub", &specs, "summary", json!("ready"))
            .unwrap()
    );
    assert_eq!(store.epoch(), 1);
    assert_eq!(notifications.load(Ordering::Relaxed), 1);

    // Private key cannot be read by peer.
    assert!(
        store
            .set_global("ext.pub", &specs, "private_note", json!("shh"))
            .unwrap()
    );
    assert!(
        store
            .read_exposed("ext.pub", "private_note", None, None)
            .is_err()
    );

    // Transactional set_many rejects whole batch if any entry is invalid.
    let mut bad = BTreeMap::new();
    bad.insert("steam:1".into(), json!(90));
    bad.insert("steam:2".into(), json!("not_a_number"));
    assert!(
        store
            .set_games_batch("ext.pub", &specs, "score", bad, false)
            .is_err()
    );
    assert_eq!(store.read_game("ext.pub", "score", "steam:1"), None);

    // Valid set_many + replace + peer read with game_keys cap.
    let mut good = BTreeMap::new();
    good.insert("steam:1".into(), json!(88));
    good.insert("steam:2".into(), json!(95));
    assert_eq!(
        store
            .set_games_batch("ext.pub", &specs, "score", good, false)
            .unwrap(),
        2
    );
    assert_eq!(
        store
            .read_exposed("ext.pub", "score", Some("steam:1"), None)
            .unwrap(),
        json!(88)
    );
    let too_many: Vec<String> = (0..501).map(|i| format!("steam:{i}")).collect();
    assert!(
        store
            .read_exposed("ext.pub", "score", None, Some(&too_many))
            .is_err()
    );

    // publish_list works and enforces list cap.
    assert!(
        store
            .publish_list("ext.pub", &specs, "featured", vec![json!("steam:1")])
            .unwrap()
    );
    assert_eq!(
        store
            .read_exposed("ext.pub", "featured", None, None)
            .unwrap(),
        json!(["steam:1"])
    );

    // Fresh PublishedDataStore hydrates `sync: true` keys from disk with zero workers!
    let reloaded = PublishedDataStore::new(layout);
    reloaded.register_specs("ext.pub", "1.4.0", &specs);
    assert_eq!(
        reloaded.read_global("ext.pub", "summary"),
        Some(json!("ready"))
    );
    assert_eq!(
        reloaded.read_game("ext.pub", "score", "steam:2"),
        Some(json!(95))
    );
    assert_eq!(reloaded.read_global("ext.pub", "private_note"), None);
}

#[test]
fn semver_peer_spec_matching() {
    assert!(permits_peer_spec(
        &["ext.a@^1.2".into()],
        "ext.a",
        Some("1.5.0")
    ));
    assert!(!permits_peer_spec(
        &["ext.a@^1.2".into()],
        "ext.a",
        Some("2.0.0")
    ));
    assert!(!permits_peer_spec(
        &["ext.a@^1.2".into()],
        "ext.a",
        Some("1.1.9")
    ));
    assert!(permits_peer_spec(
        &["ext.a@1".into()],
        "ext.a",
        Some("1.9.3")
    ));
    assert!(permits_peer_spec(&["ext.a".into()], "ext.a", Some("3.0.0")));
    assert!(!permits_peer_spec(&["ext.a@^1.2".into()], "ext.a", None));
    assert!(permits_peer_spec(&["ext.a".into()], "ext.a", None));
}
