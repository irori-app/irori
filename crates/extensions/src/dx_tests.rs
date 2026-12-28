use super::*;

#[test]
fn ext_new_check_and_build_roundtrip_across_kinds() {
    let tmp = tempfile::tempdir().unwrap();

    for (slug, kind) in [
        ("my-general-ext", ExtensionKind::General),
        ("community.ui-badges", ExtensionKind::UiSlot),
        ("community.my-store", ExtensionKind::StoreAdapter),
    ] {
        let dir = tmp.path().join(slug);
        let created = handle_ext_new(&dir, kind).unwrap();
        assert_eq!(created.exit_code, 0);

        // Verify extension.json has $schema, irori.d.ts is embedded, and index.js exists.
        let manifest_raw = std::fs::read_to_string(dir.join("extension.json")).unwrap();
        assert!(manifest_raw.contains("\"$schema\""));
        assert!(manifest_raw.contains(EXTENSION_SCHEMA_URL));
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
