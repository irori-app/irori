use super::*;

#[test]
fn matches_keyword_trims_and_caps_query() {
    let providers = vec![ExtSearchProvider {
        ext_id: "community.vault".into(),
        keyword: "rom".into(),
        label: "ROM Vault".into(),
        own_commands: HashSet::from(["open".into()]),
    }];
    let (p, q) = match_palette_search("  ROM   chrono trigger  ", &providers).unwrap();
    assert_eq!(p.ext_id, "community.vault");
    assert_eq!(q, "chrono trigger");
    assert!(match_palette_search("rom   ", &providers).is_none());
}

#[test]
fn drops_bad_items_individually_and_deduplicates() {
    let cmds = HashSet::from(["open".into()]);
    let raw = serde_json::json!([
        { "id": "1", "title": "Good", "command": "open" },
        { "id": "1", "title": "Duplicate", "command": "open" },
        { "id": "2", "title": "Foreign Cmd", "command": "other.cmd" },
        { "id": "3", "title": "Bidi\u{202E}bad", "command": "open" },
        { "id": "4", "title": "Oversized", "command": "open", "args": "x".repeat(3000) },
        { "id": "5", "title": "Also Good", "subtitle": "SNES", "command": "open", "args": { "k": 1 } }
    ]);
    let valid = validate_search_items("community.vault", &raw, &cmds);
    assert_eq!(valid.len(), 2);
    assert_eq!(valid[0].id, "1");
    assert_eq!(valid[1].id, "5");
    assert_eq!(valid[1].subtitle.as_deref(), Some("SNES"));
}
