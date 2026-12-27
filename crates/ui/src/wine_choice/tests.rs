use super::*;

fn wine(bin: &str) -> WineInstallation {
    WineInstallation {
        bin: bin.into(),
        name: bin.into(),
        ..Default::default()
    }
}

fn keys(changes: &[SettingChange]) -> Vec<(&str, bool)> {
    changes.iter().map(|(k, v)| (*k, v.is_some())).collect()
}

#[test]
fn default_and_the_default_prefix_write_nothing() {
    let setup = WineSetup::default();
    assert!(setup.changes(None, None, Path::new("/p/Game")).is_empty());
    let same = WineSetup {
        wine: None,
        prefix: "/p/Game".into(),
    };
    assert!(same.changes(None, None, Path::new("/p/Game")).is_empty());
}

#[test]
fn a_picked_build_and_prefix_are_written() {
    let setup = WineSetup {
        wine: Some(wine("/w/proton")),
        prefix: "/elsewhere".into(),
    };
    let changes = setup.changes(None, None, Path::new("/p/Game"));
    assert_eq!(
        keys(&changes),
        [("wineVersion", true), ("winePrefix", true)]
    );
    assert_eq!(
        changes[1].1,
        Some(serde_json::Value::String("/elsewhere".into()))
    );
    // The same pins again write nothing.
    assert!(
        setup
            .changes(
                Some(&wine("/w/proton")),
                Some("/elsewhere"),
                Path::new("/p/Game")
            )
            .is_empty()
    );
}

#[test]
fn going_back_to_default_resets_the_pins() {
    let setup = WineSetup::default();
    let changes = setup.changes(Some(&wine("/w/a")), Some("/x"), Path::new("/p/Game"));
    assert_eq!(
        keys(&changes),
        [("wineVersion", false), ("winePrefix", false)]
    );
}

#[test]
fn another_build_replaces_the_pinned_one() {
    let setup = WineSetup {
        wine: Some(wine("/w/b")),
        prefix: String::new(),
    };
    let changes = setup.changes(Some(&wine("/w/a")), None, Path::new("/p/Game"));
    assert_eq!(keys(&changes), [("wineVersion", true)]);
}

#[test]
fn shared_default_prefix_writes_no_override_unless_isolated() {
    let shared = Path::new("/p/Default");
    let blank = WineSetup::default();
    assert!(blank.changes(None, None, shared).is_empty());

    let same_as_shared = WineSetup {
        wine: None,
        prefix: "/p/Default".into(),
    };
    assert!(same_as_shared.changes(None, None, shared).is_empty());

    let isolated = WineSetup {
        wine: None,
        prefix: "/p/Hollow Knight".into(),
    };
    let changes = isolated.changes(None, None, shared);
    assert_eq!(keys(&changes), [("winePrefix", true)]);
    assert_eq!(
        changes[0].1,
        Some(serde_json::Value::String("/p/Hollow Knight".into()))
    );
}
