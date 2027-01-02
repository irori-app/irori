use super::*;
#[test]
fn snapshots_are_read_only_bounded_and_never_replace_files() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("example.json");
    let game = serde_json::json!({"key":"steam:3","title":"Demo","minutes":15,"total":2,"unlocked":1,"sessions":[["2026-04-15",900]]});
    let mut doc = serde_json::json!({"irori_library":1,"games":[game]});
    save_file(&file, &doc).unwrap();
    assert_eq!(read_file(&file).unwrap(), doc);
    doc["games"] = serde_json::json!([game, game]);
    assert!(validate(&doc).is_err());
    assert!(save_file(&file, &doc).is_err());
    doc["games"] = serde_json::json!([game]);
    doc["games"][0]["unlocked"] = serde_json::json!(7);
    assert!(validate(&doc).is_err());
    doc["games"][0]["unlocked"] = serde_json::json!(1);
    doc["games"][0]["path"] = serde_json::json!("/tmp/x");
    assert!(validate(&doc).is_err());
}
