use super::*;

#[test]
fn loads_jsonc_with_comments_trailing_commas_vars_and_includes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("components")).unwrap();
    std::fs::write(
        dir.path().join("components/hud.jsonc"),
        r#"{
            // HUD block with trailing comma
            "id": "hud",
            "kind": "column",
            "padding_rem": "$var.pad",
        }"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("manifest.jsonc"),
        r##"{
            /* top-level vars */
            "$vars": { "pad": 2.5, "accent": "#4FD1C5", },
            "id": "studio.demo",
            "accent": "$var.accent",
            "hud": {
                "$include": "./components/hud.jsonc",
                "max_width_rem": 38,
            },
        }"##,
    )
    .unwrap();

    let doc = load_jsonc_project(dir.path(), Path::new("manifest.jsonc")).unwrap();
    assert_eq!(doc["accent"], "#4FD1C5");
    assert_eq!(doc["hud"]["id"], "hud");
    assert_eq!(doc["hud"]["padding_rem"], 2.5);
    assert_eq!(doc["hud"]["max_width_rem"], 38);
}

#[test]
fn rejects_parent_traversal_and_cycles() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("escape.jsonc"),
        r#"{ "$include": "../secret.json" }"#,
    )
    .unwrap();
    assert!(load_jsonc_project(dir.path(), Path::new("escape.jsonc")).is_err());

    std::fs::write(dir.path().join("a.jsonc"), r#"{ "$include": "./b.jsonc" }"#).unwrap();
    std::fs::write(dir.path().join("b.jsonc"), r#"{ "$include": "./a.jsonc" }"#).unwrap();
    assert!(load_jsonc_project(dir.path(), Path::new("a.jsonc")).is_err());
}
