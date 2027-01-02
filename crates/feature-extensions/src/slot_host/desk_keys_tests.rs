use super::*;
use std::collections::BTreeMap;

#[test]
fn enforces_reserved_keys_toggle_and_global_when() {
    let mut reg = DeclarativeKeyRegistry::default();
    assert!(
        reg.register("community.a", "bad", "ctrl+k", None, "Bad".into())
            .is_err()
    );
    assert!(
        reg.register(
            "community.a",
            "bad2",
            "ctrl+alt+p",
            Some("game.installed".into()),
            "Bad".into()
        )
        .is_err()
    );
    reg.register(
        "community.a",
        "sync",
        "Shift+Ctrl+Y",
        Some("ready".into()),
        "Sync".into(),
    )
    .unwrap();
    let empty = BTreeMap::new();
    assert!(reg.resolve_keypress("ctrl+shift+y", &empty).is_none());
    let mut data = BTreeMap::new();
    data.insert(
        "community.a".into(),
        BTreeMap::from([("ready".into(), serde_json::Value::Bool(true))]),
    );
    assert_eq!(
        reg.resolve_keypress("ctrl+shift+y", &data)
            .map(|b| b.command.as_str()),
        Some("sync")
    );
    reg.toggle_binding("community.a", "sync", false);
    assert!(reg.resolve_keypress("ctrl+shift+y", &data).is_none());
}
