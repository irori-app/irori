use super::*;

#[test]
fn sidebar_search_accepts_single_line_unicode() {
    assert!(valid_query(&"界".repeat(256)));
    for input in [" ", "one\ntwo", "bad\0", &"界".repeat(257)] {
        assert!(!valid_query(input));
    }
}

#[test]
fn palette_snapshot_expires_on_reinstall_or_relabel() {
    let original = SidebarCommand {
        label: "Compass · Reset".into(),
        ext: "example.compass".into(),
        id: "reset".into(),
        revision: 1,
        query: None,
    };
    let query = SidebarCommand {
        id: "search_wiki".into(),
        ..original.clone()
    };
    assert_eq!(
        query.for_query("wiki orbital").unwrap().query.as_deref(),
        Some("orbital")
    );
    assert!(query.for_query("wiki ").is_none());
    assert!(query.for_query("news orbital").is_none());
    assert!(original.for_query("reset orbital").is_none());
    let cached = [original.clone()];
    let mut stale = original.clone();
    stale.revision += 1;
    assert!(!cached.contains(&stale));
    let renamed = SidebarCommand {
        label: "Other".into(),
        ..original
    };
    assert!(!cached.contains(&renamed));
}
