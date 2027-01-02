use super::*;

#[test]
fn ext_new_check_and_build_roundtrip_across_kinds() {
    let tmp = tempfile::tempdir().unwrap();

    for (slug, kind) in [
        ("my-general-ext", ExtensionKind::General),
        ("community.ui-badges", ExtensionKind::UiSlot),
        ("community.my-store", ExtensionKind::StoreAdapter),
        ("community.puzzles", ExtensionKind::Collection),
        ("community.covers", ExtensionKind::Artwork),
    ] {
        let dir = tmp.path().join(slug);
        let created = handle_ext_new(&dir, kind).unwrap();
        assert_eq!(created.exit_code, 0);

        // Verify extension.json has $schema, irori.d.ts is embedded, and index.js exists.
        let manifest_raw = std::fs::read_to_string(dir.join("extension.json")).unwrap();
        assert!(manifest_raw.contains("\"$schema\""));
        assert!(manifest_raw.contains("./extension-v1.schema.json"));
        assert_eq!(
            std::fs::read_to_string(dir.join("extension-v1.schema.json")).unwrap(),
            SCHEMA
        );
        let m: crate::ExtensionManifest = serde_json::from_str(&manifest_raw).unwrap();
        assert!(!m.events.is_legacy());
        let bundle = std::fs::read_to_string(dir.join("index.js")).unwrap();
        for hook in m.events.declared() {
            assert!(bundle.contains(&format!("irori.registerHook(\"{hook}\"")));
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("irori.d.ts")).unwrap(),
            irori_d_ts()
        );
        assert!(dir.join("index.js").is_file());

        // Refuses to overwrite existing extension.json.
        assert!(handle_ext_new(&dir, kind).is_err());

        // Check directory (hub strict + JSON output).
        let checked = handle_ext_check(&dir, true, true).unwrap();
        assert_eq!(checked.exit_code, 0, "stdout: {}", checked.stdout);
        let dir_report: ExtValidationReport = serde_json::from_str(&checked.stdout).unwrap();
        assert!(dir_report.is_ok());
        assert!(dir_report.bundle_sha256.is_some());

        // Build .irori-ext.zip via handle_ext_build(dir) and check the zip!
        let built = handle_ext_build(&dir).unwrap();
        assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);
        let zip_path = tmp.path().join(format!(
            "{}.irori-ext.zip",
            dir_report.ext_id.as_deref().unwrap()
        ));
        assert!(zip_path.is_file());

        let zip_checked = handle_ext_check(&zip_path, true, true).unwrap();
        assert_eq!(zip_checked.exit_code, 0, "stdout: {}", zip_checked.stdout);
        let zip_report: ExtValidationReport = serde_json::from_str(&zip_checked.stdout).unwrap();
        assert!(zip_report.is_ok());
        assert_eq!(zip_report.bundle_sha256, dir_report.bundle_sha256);
    }
}

#[test]
fn ext_check_rejects_invalid_hosts_sensitive_fs_roots_and_non_hub_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bad-ext");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("index.js"),
        "irori.registerHook('metadata.resolve', () => ({}));",
    )
    .unwrap();
    std::fs::write(
        dir.join("extension.json"),
        serde_json::json!({
            "manifest_version": 1,
            "id": "local.bad",
            "name": "Bad Ext",
            "version": "dev",
            "api_version": "1",
            "entry": "index.js",
            "permissions": {
                "hosts": ["http://insecure.example.com", "https://127.0.0.1"],
                "ui_slots": ["nonexistent_slot"],
                "fs_read_roots": ["/etc"]
            }
        })
        .to_string(),
    )
    .unwrap();

    let res = handle_ext_check(&dir, true, true).unwrap();
    assert_eq!(res.exit_code, 1);
    let report: ExtValidationReport = serde_json::from_str(&res.stdout).unwrap();
    assert!(!report.is_ok());
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"hub_id_format"));
    assert!(codes.contains(&"hub_semver"));
    assert!(codes.contains(&"invalid_host"));
    assert!(codes.contains(&"unknown_ui_slot"));
    assert!(codes.contains(&"forbidden_fs_root"));

    // Build must fail with exit_code 1 when validation fails.
    let build_res = handle_ext_build(&dir).unwrap();
    assert_eq!(build_res.exit_code, 1);
    assert!(build_res.stderr.contains("FAIL:"));
}

#[test]
fn irori_d_ts_covers_core_hooks_and_host_capabilities() {
    let dts = irori_d_ts();
    assert!(dts.contains("registerHook"));
    assert!(dts.contains("callHost"));
    assert!(dts.contains("host.http.fetch"));
    assert!(dts.contains("host.kv.get"));
    assert!(dts.contains("host.secrets.get"));
    assert!(dts.contains("host.fs.read"));
    assert!(dts.contains("SurfaceFrame"));
    assert!(dts.contains("namespace ui"));
    assert!(dts.contains("namespace data"));
}

#[test]
fn zero_node_ts_new_check_and_ai_context_and_lint_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let ts_dir = tmp.path().join("community.ts-demo");
    let created = handle_ext_new_with_ts(&ts_dir, ExtensionKind::UiSlot, true).unwrap();
    assert_eq!(created.exit_code, 0);
    assert!(ts_dir.join("index.ts").is_file());
    let checked = handle_ext_check(&ts_dir, true, true).unwrap();
    assert_eq!(checked.exit_code, 0, "stdout: {}", checked.stdout);

    let ai = run_ext_cli(&[
        "ai-context".into(),
        "--kind".into(),
        "ui-slot".into(),
        "--goal".into(),
        "live achievements tracker and download pause".into(),
        "--json".into(),
    ])
    .unwrap();
    assert_eq!(ai.exit_code, 0);
    let packet: serde_json::Value = serde_json::from_str(&ai.stdout).unwrap();
    assert_eq!(packet["typescript_zero_node"], true);
    assert_eq!(
        packet["suggested_manifest"]["permissions"]["achievements_write"],
        true
    );
    assert_eq!(
        packet["suggested_manifest"]["permissions"]["downloads_control"],
        true
    );

    assert_eq!(
        lint::normalize_keybinding("Shift+Ctrl+J").unwrap(),
        "ctrl+shift+j"
    );
    assert!(lint::normalize_keybinding("ctrl+k").is_err());
    assert!(lint::normalize_keybinding("shift+a").is_err());
    assert!(lint::validate_search_keyword("ra-score").is_ok());
    assert!(lint::validate_search_keyword("settings").is_err());
    assert!(lint::validate_global_when_expr("filters[0].when", "ext.demo.active").is_ok());
    assert!(lint::validate_global_when_expr("filters[0].when", "game.is_installed").is_err());

    let mut translations = std::collections::BTreeMap::new();
    let mut pt = std::collections::BTreeMap::new();
    pt.insert("btn.sync".into(), "Sincronizar".into());
    translations.insert("pt".into(), pt);
    assert_eq!(
        lint::resolve_manifest_translation(&translations, "pt-BR", "btn.sync"),
        "Sincronizar"
    );
}

#[test]
fn five_demo_extensions_pass_strict_hub_check() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/extensions");
    for slug in [
        "live-ra-tracker",
        "play-guard-automator",
        "smart-curator",
        "lan-rom-vault",
        "pulse-bridge-pair",
    ] {
        let dir = root.join(slug);
        let checked = handle_ext_check(&dir, true, true).unwrap();
        assert_eq!(checked.exit_code, 0, "{slug} failed: {}", checked.stdout);
        let report: ExtValidationReport = serde_json::from_str(&checked.stdout).unwrap();
        assert!(report.is_ok(), "{slug} errors: {:?}", report.diagnostics);
        assert_eq!(
            report.warning_count(),
            0,
            "{slug} warnings: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn reference_launchfix_extension_passes_hub_strict_validation() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let launchfix_dir = manifest_dir
        .join("../..")
        .join("examples/extensions/launchfix");
    let report = validate_extension_dir(&launchfix_dir, true);
    assert!(
        report.is_ok(),
        "launchfix extension failed hub validation: {:?}",
        report.diagnostics
    );
    assert_eq!(report.warning_count(), 0);
    assert_eq!(report.ext_id.as_deref(), Some("community.launchfix"));
    assert!(report.bundle_sha256.is_some());
}

#[test]
fn new_preserves_existing_work_and_build_failures_keep_the_previous_zip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("community.existing");
    std::fs::create_dir(&path).unwrap();
    let entry = path.join("index.js");
    std::fs::write(&entry, "keep me").unwrap();
    assert!(handle_ext_new(&path, ExtensionKind::General).is_err());
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), "keep me");
    assert!(!path.join("extension.json").exists());
    std::fs::remove_file(&entry).unwrap();
    handle_ext_new(&path, ExtensionKind::General).unwrap();
    let original = std::fs::read(&entry).unwrap();
    assert!(handle_ext_build_to(&path, Some(&entry)).is_err());
    assert_eq!(std::fs::read(&entry).unwrap(), original);
    let zip = path.join("output.zip");
    handle_ext_build_to(&path, Some(&zip)).unwrap();
    let bytes = std::fs::read(&zip).unwrap();
    handle_ext_build_to(&path, Some(&zip)).unwrap();
    assert!(validate_extension_zip(&zip, true).unwrap().is_ok());
    assert_eq!(std::fs::read(&zip).unwrap().len(), bytes.len());
    let before_failure = std::fs::read(&zip).unwrap();
    std::fs::File::create(path.join("oversized.bin"))
        .unwrap()
        .set_len(MAX_EXT_ARCHIVE_UNPACKED_BYTES + 1)
        .unwrap();
    assert!(handle_ext_build_to(&path, Some(&zip)).is_err());
    assert_eq!(std::fs::read(&zip).unwrap(), before_failure);
}

#[test]
fn manifest_schema_and_types_follow_rust_and_the_real_starters() {
    use serde_json::Value;
    use std::collections::BTreeSet;
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    assert_eq!(schema["$id"], EXTENSION_SCHEMA_URL);
    let props = &schema["properties"];
    let dts = irori_d_ts();
    let fields = |name: &str| {
        dts.split_once(&format!("export interface {name} {{"))
            .unwrap()
            .1
            .split_once('}')
            .unwrap()
            .0
            .lines()
            .filter_map(|line| line.trim().split_once(':'))
            .map(|(key, _)| key.trim_end_matches('?').to_owned())
            .collect::<BTreeSet<_>>()
    };
    let keys = |value: &Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    // Optional grants are absent from older signed manifests. Exercise both
    // their non-empty wire keys and their actual default values.
    let populated = serde_json::to_value(ExtensionPermissions {
        library_write: true,
        collections_read: true,
        collections_write: true,
        achievements_read: true,
        achievements_write: true,
        sessions_read: true,
        sessions_write: true,
        downloads_read: true,
        downloads_control: true,
        game_events: true,
        peers: vec!["demo.status@1".into()],
        ..Default::default()
    })
    .unwrap();
    let mut permissions = serde_json::to_value(ExtensionPermissions::default()).unwrap();
    for (key, value) in populated.as_object().unwrap() {
        if permissions.get(key).is_none() {
            permissions[key] = if value.is_array() {
                serde_json::json!([])
            } else {
                serde_json::json!(false)
            };
        }
    }
    assert_eq!(
        serde_json::from_value::<ExtensionPermissions>(permissions.clone()).unwrap(),
        ExtensionPermissions::default()
    );
    let declared = &props["permissions"]["properties"];
    assert_eq!(keys(declared), keys(&permissions));
    assert_eq!(keys(&permissions), fields("ExtensionPermissions"));
    assert_eq!(keys(props), fields("ExtensionManifest"));
    assert_eq!(
        keys(&props["commands"]["items"]["properties"]),
        fields("CommandSpec")
    );
    let compass: Value = serde_json::from_str(include_str!(
        "../../../examples/extensions/compass/extension.json"
    ))
    .unwrap();
    let manifest: crate::ExtensionManifest = serde_json::from_value(compass.clone()).unwrap();
    manifest.validate_commands().unwrap();
    assert_eq!(
        serde_json::to_value(&manifest.commands).unwrap(),
        compass["commands"]
    );
    for (name, value) in permissions.as_object().unwrap() {
        assert_eq!(value, &declared[name]["default"]);
        let ts_type = match name.as_str() {
            "ui_slots" => "UiSlotKind[]",
            _ if value.is_array() => "string[]",
            _ => "boolean",
        };
        assert!(dts.contains(&format!("{name}?: {ts_type};")));
    }
    let events = &props["events"]["items"]["anyOf"][0]["enum"];
    for event in events.as_array().unwrap() {
        let name = event.as_str().unwrap();
        assert!(dts.contains(&format!("| \"{name}\"")));
        assert_eq!(
            irori_helper_ipc::extension_events::observed_hook_bit(name) == 0,
            irori_helper_ipc::extension_events::GAME_EVENTS.contains(&name)
        );
    }
    assert_eq!(
        events.as_array().unwrap().len(),
        7 + irori_helper_ipc::extension_events::GAME_EVENTS.len()
    );
    let slots = &declared["ui_slots"]["items"]["anyOf"];
    assert_eq!(slots[1]["pattern"], "^slot:[a-z0-9_.-]{1,48}$");
    assert!(dts.contains("`slot:${string}`"));
    for slot in slots[0]["enum"].as_array().unwrap() {
        let slot: crate::UiSlotKind = serde_json::from_value(slot.clone()).unwrap();
        assert!(dts.contains(&format!("| \"{}\"", slot.as_str())));
    }

    use ExtensionKind::*;
    let tmp = tempfile::tempdir().unwrap();
    for kind in [General, UiSlot, StoreAdapter, Artwork, Collection] {
        let dir = tmp.path().join(format!("community.{kind:?}"));
        handle_ext_new(&dir, kind).unwrap();
        let (manifest, bundle) = crate::consent::load_extension_dir(&dir).unwrap();
        let mut actual = keys(&serde_json::to_value(&manifest).unwrap());
        actual.insert("$schema".into());
        // Controls are optional. Require parity for the complete public
        // schema and every field actually emitted by each starter.
        let mut expected = keys(props);
        for optional in ["options", "commands"] {
            if !actual.contains(optional) {
                expected.remove(optional);
            }
        }
        assert_eq!(expected, actual);
        let defs = &schema["$defs"];
        assert_eq!(fields("Options"), keys(&defs["options"]["properties"]));
        assert_eq!(fields("OptionField"), keys(&defs["field"]["properties"]));
        let controls = defs["field"]["properties"]["control"]["oneOf"]
            .as_array()
            .unwrap();
        assert_eq!(controls.len(), 4);
        for control in controls {
            let name = control["properties"]["type"]["const"].as_str().unwrap();
            assert!(dts.contains(&format!("type: \"{name}\"")));
        }
        for event in manifest.events.declared() {
            assert!(bundle.contains(&format!("registerHook(\"{event}\"")));
            assert!(dts.contains(&format!("\"{event}\": {{ input:")));
        }
        assert!(
            manifest.events.declared().count() == bundle.matches("irori.registerHook(").count()
        );
        let store = crate::ConsentStore::new(crate::ExtensionStorageLayout::under(
            &tmp.path().join("profile"),
        ));
        store.install_with_consent(&dir).unwrap();
        let (installed, source, _) = store.verify_installed_before_spawn(&manifest.id).unwrap();
        assert_eq!(manifest, installed);
        assert_eq!(bundle, source);
    }
}

#[test]
fn exclude_local_fixtures_secrets_and_nested_archives_from_distribution() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("community.private");
    handle_ext_new(&dir, ExtensionKind::Collection).unwrap();
    std::fs::create_dir(dir.join("fixtures")).unwrap();
    for name in [
        "fixtures/data.json",
        "input.json",
        "RESPONSEs.json",
        "tokens.json",
        "signing.key",
        "TEST.ZIP",
        "secrets.json",
        "release.json",
        "demo.test.js",
    ] {
        std::fs::write(dir.join(name), "private").unwrap();
    }
    std::fs::write(dir.join("assets.json"), "{}").unwrap();
    let files = collect_package_files(&dir).unwrap();
    assert!(files.iter().any(|(name, _)| name == "assets.json"));
    assert_eq!(files.len(), 5);
}
