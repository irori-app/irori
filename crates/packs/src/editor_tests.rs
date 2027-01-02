//! The starter and the ZIP must be usable in an editor with no network.
use crate::cli::{PackNewOptions, handle_pack_new};

fn starter(dir: &std::path::Path) -> PackNewOptions {
    PackNewOptions {
        dir: dir.to_owned(),
        name: Some("Aurora".into()),
        id: Some("community.aurora".into()),
        author: None,
    }
}

#[test]
fn generated_folder_and_zip_resolve_the_same_local_schema() {
    use std::io::Read;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("studio");
    handle_pack_new(&starter(&dir)).unwrap();
    let manifest = std::fs::read(dir.join("manifest.json")).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(doc["$schema"], "./pack-v2.schema.json");
    let schema = std::fs::read(dir.join("pack-v2.schema.json")).unwrap();
    assert_eq!(schema.as_slice(), include_bytes!("pack-v2.schema.json"));
    let schema_json: serde_json::Value = serde_json::from_slice(&schema).unwrap();
    assert_eq!(schema_json["$id"], crate::PACK_SCHEMA_URL);
    assert_eq!(
        schema_json["properties"]["manifest_version"]["const"],
        crate::PACK_MANIFEST_VERSION_V2
    );
    let archive = tmp.path().join("aurora.irori-pack.zip");
    crate::archive::build_pack_archive(&dir, &archive).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
    for (file, original) in [("manifest.json", manifest), ("pack-v2.schema.json", schema)] {
        let mut copy = Vec::new();
        zip.by_name(file).unwrap().read_to_end(&mut copy).unwrap();
        assert_eq!(original, copy);
    }
}

#[test]
fn never_replace_or_trust_an_existing_editor_schema() {
    let tmp = tempfile::tempdir().unwrap();
    let schema = tmp.path().join("pack-v2.schema.json");
    std::fs::write(&schema, b"mine").unwrap();
    assert!(handle_pack_new(&starter(tmp.path())).is_err());
    assert_eq!(std::fs::read(&schema).unwrap(), b"mine");
    assert!(!tmp.path().join("manifest.json").exists());
}

#[test]
fn leave_an_existing_manifest_and_its_directory_alone() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("manifest.json"), b"mine").unwrap();
    assert!(handle_pack_new(&starter(tmp.path())).is_err());
    assert!(!tmp.path().join("pack-v2.schema.json").exists());
}

#[cfg(unix)]
#[test]
fn starter_does_not_follow_broken_output_links() {
    for name in ["manifest.json", "pack-v2.schema.json"] {
        let temp = tempfile::tempdir().unwrap();
        let external = temp.path().join("elsewhere");
        let dir = temp.path().join("project");
        std::fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&external, dir.join(name)).unwrap();
        assert!(handle_pack_new(&starter(&dir)).is_err());
        assert!(!external.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
}

#[test]
fn editor_preset_and_option_lists_follow_native_controls() {
    use irori_addon_options::{HOME_PRESETS, Target};
    use serde_json::{Value, json};
    let schema: Value = serde_json::from_str(include_str!("pack-v2.schema.json")).unwrap();
    assert_eq!(schema["$defs"]["preset"]["enum"], json!(HOME_PRESETS));
    let field = &schema["$defs"]["option"];
    let choices = field["properties"]["target"]["enum"].as_array().unwrap();
    let alternatives = field["oneOf"].as_array().unwrap();
    assert_eq!(alternatives.len(), choices.len());
    for key in [
        Target::Accent,
        Target::GameAccent,
        Target::Density,
        Target::Home,
        Target::Lift,
        Target::Radius,
        Target::Sidebar,
        Target::Typography,
        Target::Opacity,
        Target::Border,
    ] {
        assert!(choices.contains(&json!(key)));
        assert_eq!(
            alternatives
                .iter()
                .filter(|item| item["properties"]["target"]["const"] == json!(key))
                .count(),
            1
        );
    }
    assert_eq!(choices.len(), 10);
    assert!(!choices.contains(&json!(Target::Setting)));
}

#[test]
fn editor_references_are_local_and_all_example_properties_have_hints() {
    use serde_json::Value;
    fn check_refs(root: &Value, value: &Value) {
        match value {
            Value::Array(values) => values.iter().for_each(|v| check_refs(root, v)),
            Value::Object(map) => {
                if let Some(reference) = map.get("$ref") {
                    let path = reference.as_str().unwrap().strip_prefix('#').unwrap();
                    assert!(
                        root.pointer(path).is_some(),
                        "unresolved schema reference {path}"
                    );
                }
                map.values().for_each(|v| check_refs(root, v));
            }
            _ => {}
        }
    }
    fn check_keys(root: &Value, node: &Value, value: &Value) {
        let node = node.get("$ref").map_or(node, |v| {
            root.pointer(v.as_str().unwrap().strip_prefix('#').unwrap())
                .unwrap()
        });
        if let Some(expected) = node.get("const") {
            assert_eq!(value, expected);
        }
        if let Some(allowed) = node["enum"].as_array() {
            assert!(allowed.contains(value), "unknown example value {value}");
        }
        match value {
            Value::Object(map) => {
                let branch = node["oneOf"].as_array().and_then(|choices| {
                    choices.iter().find(|choice| match map.get("target") {
                        Some(target) => choice["properties"]["target"]["const"] == *target,
                        None => choice["type"] == "object",
                    })
                });
                for (key, value) in map {
                    let next = branch
                        .and_then(|b| b["properties"].get(key))
                        .or_else(|| branch.and_then(|b| b.get("additionalProperties")))
                        .or_else(|| node["properties"].get(key))
                        .or_else(|| node.get("additionalProperties"));
                    assert!(next.is_some(), "missing schema hint for {key}");
                    check_keys(root, next.unwrap(), value);
                }
            }
            Value::Array(values) => values
                .iter()
                .for_each(|v| check_keys(root, &node["items"], v)),
            _ => {}
        }
    }
    let schema: Value = serde_json::from_str(include_str!("pack-v2.schema.json")).unwrap();
    check_refs(&schema, &schema);
    for source in [
        include_str!("../examples/aurora/manifest.json"),
        include_str!("../examples/cinema/manifest.json"),
        include_str!("../examples/compact/manifest.json"),
    ] {
        let doc: Value = serde_json::from_str(source).unwrap();
        check_keys(&schema, &schema, &doc);
    }
}
