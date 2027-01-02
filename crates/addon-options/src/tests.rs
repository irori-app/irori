use super::*;
use serde_json::json;

fn extension() -> Schema {
    serde_json::from_value(json!({"version":1,"fields":[
       {"id":"enabled","label":{"en":"Show","pt_BR":"Mostrar"},"target":"setting","control":{"type":"toggle","default":true}},
       {"id":"limit","label":"Length","target":"setting","control":{"type":"number","min":2,"max":8,"step":2,"default":4}},
       {"id":"shade","label":"Cover","target":"setting","control":{"type":"color","default":"#ff8800"}},
       {"id":"mode","label":"Mode","target":"setting","control":{"type":"select","default":"list","choices":[{"value":"list","label":"List"},{"value":"cards","label":"Cards"}]}}
    ]})).unwrap()
}

#[test]
fn choices_are_typed_limited_and_localized() {
    let schema = extension();
    schema.validate(Owner::Extension).unwrap();
    assert!(schema.validate(Owner::Pack).is_err());
    let mut saved = Selection::default();
    assert_eq!(schema.fields[0].label.resolve("pt-BR"), "Mostrar");
    assert_eq!(schema.fields[0].label.resolve("tr"), "Show");
    for (i, bad) in [
        json!("false"),
        json!(3),
        json!("../art"),
        json!("arbitrary"),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(saved.set(&schema.fields[i], Some(bad)).is_err());
    }
    for (i, good) in [json!(false), json!(6), json!("#079fcA"), json!("cards")]
        .into_iter()
        .enumerate()
    {
        saved.set(&schema.fields[i], Some(good.clone())).unwrap();
        assert_eq!(saved.get(&schema.fields[i]), good);
    }
    assert!(schema.fields.iter().all(|f| saved.overridden(f)));
    saved.set(&schema.fields[1], None).unwrap();
    assert_eq!(saved.get(&schema.fields[1]), 4);
    assert!(!saved.overridden(&schema.fields[1]));
}

#[test]
fn older_versions_are_not_overwritten_by_migration() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Store::new(tmp.path(), Owner::Extension);
    let id = "community.reader";
    let v1 = extension();
    db.change(id, &v1, "limit", Some(json!(8))).unwrap();
    db.change(id, &v1, "enabled", Some(json!(false))).unwrap();
    let mut v2 = v1.clone();
    v2.version = 2;
    v2.fields[1].control = Control::Number {
        default: 2,
        min: 2,
        max: 4,
        step: 1,
    };
    let current = db.load(id, &v2).unwrap().values(&v2);
    assert_eq!(current["limit"], 2);
    assert_eq!(current["enabled"], false);
    db.change(id, &v2, "enabled", None).unwrap();
    assert_eq!(db.load(id, &v2).unwrap().values(&v2)["enabled"], true);
    let old = db.load(id, &v1).unwrap().values(&v1);
    assert_eq!(old["limit"], 8);
    assert_eq!(old["enabled"], false);
    assert_eq!(
        db.load("community.other", &v1).unwrap(),
        Selection::default()
    );
    let mut v3 = v2.clone();
    v3.version = 3;
    v3.fields[1].control = Control::Toggle { default: true };
    assert_eq!(db.load(id, &v3).unwrap().values(&v3)["limit"], true);
    assert!(
        db.change("../other", &v3, "limit", Some(json!(true)))
            .is_err()
    );
}

#[test]
fn malformed_options_cannot_name_paths_or_execute_code() {
    let mut s = extension();
    for name in [
        "__proto__",
        "../../secrets",
        "a.b",
        "",
        "prototype",
        "constructor",
    ] {
        s.fields[0].id = name.into();
        assert!(s.validate(Owner::Extension).is_err());
    }
    s.fields[0].id = "limit".into();
    assert!(s.validate(Owner::Extension).is_err());
    s.fields[0].id = "safe".into();
    s.fields[1].control = Control::Number {
        min: i32::MIN,
        max: i32::MAX,
        step: 0,
        default: 0,
    };
    assert!(s.validate(Owner::Extension).is_err());
    let mut args = serde_json::to_value(extension()).unwrap();
    args["fields"][0]["target"] = json!("permissions.hosts");
    assert!(serde_json::from_value::<Schema>(args).is_err());
}

#[cfg(unix)]
#[test]
fn preference_symlinks_do_not_redirect_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(external.path(), tmp.path().join("addon-options")).unwrap();
    let db = Store::new(tmp.path(), Owner::Extension);
    assert!(
        db.change("community.demo", &extension(), "limit", Some(json!(2)))
            .is_err()
    );
    assert!(external.path().read_dir().unwrap().next().is_none());
}

#[test]
fn batch_validates_before_writing_and_merges_only_touched_controls() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = Store::new(dir.path(), Owner::Extension);
    let schema = extension();
    let id = "demo";
    let original = prefs
        .change(id, &schema, "enabled", Some(json!(false)))
        .unwrap();
    let mut draft = original.clone();
    draft.set(&schema.fields[0], None).unwrap();
    draft.set(&schema.fields[1], Some(json!(6))).unwrap();
    prefs
        .change(id, &schema, "shade", Some(json!("#bb3366")))
        .unwrap();
    let edits = draft.changes(&original, &schema);
    assert_eq!(edits.len(), 2);
    let saved = prefs
        .change_many(
            id,
            &schema,
            edits.iter().map(|(k, v)| (k.as_str(), v.clone())),
        )
        .unwrap();
    assert!(!saved.overridden(&schema.fields[0]));
    assert_eq!(saved.get(&schema.fields[1]), 6);
    assert_eq!(saved.get(&schema.fields[2]), "#bb3366");
    assert!(
        prefs
            .change_many(
                id,
                &schema,
                [("enabled", Some(json!(false))), ("limit", Some(json!(7)))]
            )
            .is_err()
    );
    assert_eq!(prefs.load(id, &schema).unwrap(), saved);
}

#[test]
fn granular_permissions_preserve_legacy_fingerprint_and_validate_bounds() {
    let legacy = r#"{"hosts":[],"library_read":true,"metadata_write":false,"pre_launch_hook":false,"store_adapter":false,"ui_slots":[],"kv":false,"secrets":false,"fs_read_roots":[],"launch_uri_schemes":[],"multi_account":false}"#;
    let parsed: ExtensionPermissions = serde_json::from_str(legacy).unwrap();
    assert_eq!(serde_json::to_string(&parsed).unwrap(), legacy);
    assert!(parsed.has_library_read(LibraryReadScope::Games));
    assert!(parsed.has_library_read(LibraryReadScope::Playtime));
    assert!(!parsed.has_library_read(LibraryReadScope::Hidden));
    assert!(!parsed.has_library_read(LibraryReadScope::Paths));

    let mut bad_bg = ExtensionPermissions::default();
    bad_bg.background.every_secs = Some(300);
    assert!(bad_bg.validate_extended().is_err());
    bad_bg.background.every_secs = Some(900);
    bad_bg.background.playing_secs = Some(5);
    assert!(bad_bg.validate_extended().is_err());
    bad_bg.background.playing_secs = Some(601);
    assert!(bad_bg.validate_extended().is_err());
    bad_bg.background.playing_secs = Some(30);
    bad_bg.network.rate_per_sec = Some(11);
    assert!(bad_bg.validate_extended().is_err());
    bad_bg.network.rate_per_sec = Some(5);
    bad_bg.files.picks.push(FilePickPermission {
        id: "roms".into(),
        kind: FilePickKind::Folder,
        access: FileAccess::Read,
        purpose: "ROM folder".into(),
        grant: FileGrantTarget::Parent,
    });
    assert!(bad_bg.validate_extended().is_err());
    bad_bg.files.picks[0].kind = FilePickKind::File;
    assert!(bad_bg.validate_extended().is_ok());
}

#[test]
fn extension_settings_schema_validates_controls_and_translations() {
    let schema: ExtensionSettingsSchema = serde_json::from_value(json!({
        "version": 1,
        "fields": [
            { "id": "api_key", "label": "API Key", "control": { "type": "secret", "placeholder": "Paste key" } },
            { "id": "nas_url", "label": "NAS Origin", "control": { "type": "local_origin", "default": "http://192.168.1.5:8080" } },
            { "id": "tags", "label": "Tags", "control": { "type": "multiselect", "default": ["a"], "choices": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }] } },
            { "id": "sync_now", "label": "Sync", "control": { "type": "button", "action_id": "run_sync" } },
            { "id": "state", "label": "Status", "control": { "type": "status", "data_key": "sync_state" } }
        ],
        "translations": {
            "en": { "hello": "Hello" },
            "pt": { "hello": "Ola" }
        }
    })).unwrap();
    schema.validate().unwrap();
    assert!(schema.field("api_key").unwrap().control.is_secret());
    assert_eq!(schema.translate("pt-BR", "hello"), Some("Ola"));
    assert_eq!(schema.translate("ja", "hello"), Some("Hello"));
}
