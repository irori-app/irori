use super::*;

#[test]
fn registry_persists_strips_non_inheritable_keys_and_indexes_canonically() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefixes.json");
    let pfx_dir = dir.path().join("MyPrefix");
    std::fs::create_dir_all(&pfx_dir).unwrap();

    let reg = PrefixRegistry::load_from(file.clone());
    let mut raw = GameSettingsOverrides::default();
    raw.set("enableEsync", serde_json::json!(true));
    // Must be stripped to prevent recursion/identity leakage.
    raw.set("winePrefix", serde_json::json!("/evil/recursive"));
    raw.set("targetExe", serde_json::json!("/evil.exe"));

    let saved = reg
        .upsert(PrefixRecord {
            id: String::new(),
            name: "RPG Modding".into(),
            path: pfx_dir.clone(),
            settings: raw,
            tool_games: Vec::new(),
            arch: Some("win64".into()),
            created_at: String::new(),
        })
        .unwrap();

    assert_eq!(saved.id, "rpg-modding");
    assert!(saved.settings.is_overridden("enableEsync"));
    assert!(!saved.settings.is_overridden("winePrefix"));
    assert!(!saved.settings.is_overridden("targetExe"));

    // Reload from disk and verify round-trip.
    let reloaded = PrefixRegistry::load_from(file);
    assert!(reloaded.is_managed(&pfx_dir));
    assert_eq!(
        reloaded.display_name(&pfx_dir).as_deref(),
        Some("RPG Modding")
    );
    let found = reloaded.find_by_id("rpg-modding").unwrap();
    assert_eq!(found.name, "RPG Modding");
    assert!(found.settings.is_overridden("enableEsync"));
    assert!(!found.settings.is_overridden("winePrefix"));
}

#[test]
fn registry_tool_visibility_and_export_import_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefixes.json");
    let pfx_dir = dir.path().join("ModBox");
    std::fs::create_dir_all(&pfx_dir).unwrap();

    let reg = PrefixRegistry::load_from(file.clone());
    let tool_id = GameId::new(Runner::Sideload, "mo2-tool");
    reg.register_tool(&pfx_dir, &tool_id, false).unwrap();
    assert!(reg.hidden_tool_ids().contains(&tool_id));

    reg.set_tool_visibility(&tool_id, true).unwrap();
    assert!(!reg.hidden_tool_ids().contains(&tool_id));

    let exported = reg.export_store_json().unwrap();
    let file2 = dir.path().join("prefixes2.json");
    let reg2 = PrefixRegistry::load_from(file2);
    assert_eq!(reg2.import_store_json(&exported), 1);
    assert!(reg2.is_managed(&pfx_dir));

    // Crafted backup payloads with traversal or non-absolute paths are skipped.
    let bad = serde_json::json!({
        "version": 1,
        "prefixes": [
            { "id": "evil1", "name": "Evil", "path": "/tmp/../../etc" },
            { "id": "evil2", "name": "Relative", "path": "relative/prefix" }
        ]
    });
    assert_eq!(reg2.import_store_json(&bad), 0);
}
