use super::*;

#[test]
fn pack_new_check_fix_and_build_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let draft_dir = tmp.path().join("ember-dusk");

    // 1. Minimal local draft passes local check, fails --hub.
    let created = create_starter(
        &PackNewOptions {
            dir: draft_dir.clone(),
            name: Some("Ember Dusk".to_string()),
            id: None,
            author: None,
        },
        ValidationProfile::LocalDraft,
    )
    .unwrap();
    assert_eq!(created.exit_code, 0);

    let local_check = handle_pack_check(&PackCheckOptions {
        target: draft_dir.clone(),
        fix: false,
        hub: false,
        json: true,
    })
    .unwrap();
    assert_eq!(local_check.exit_code, 0);
    let parsed: ValidationReport = serde_json::from_str(&local_check.stdout).unwrap();
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.code == "manifest.draft_only")
    );
    assert_eq!(parsed.pack_id.as_deref(), Some("local.ember-dusk"));

    let hub_fail = handle_pack_check(&PackCheckOptions {
        target: draft_dir.clone(),
        fix: false,
        hub: true,
        json: false,
    })
    .unwrap();
    assert_eq!(hub_fail.exit_code, 1);

    // 2. Hub-ready pack with low contrast gets repaired by --fix and builds cleanly.
    let hub_dir = tmp.path().join("community.ember-dusk");
    let created_hub = handle_pack_new(&PackNewOptions {
        dir: hub_dir.clone(),
        name: Some("Ember Dusk".to_string()),
        id: Some("community.ember-dusk".to_string()),
        author: Some("Irori".to_string()),
    })
    .unwrap();
    assert_eq!(created_hub.exit_code, 0);

    // Corrupt foreground contrast to test --fix.
    let manifest_path = hub_dir.join("manifest.json");
    let broken = std::fs::read_to_string(&manifest_path)
        .unwrap()
        .replace("#f3effa", "#1a1820");
    std::fs::write(&manifest_path, broken).unwrap();

    let fixed = handle_pack_check(&PackCheckOptions {
        target: hub_dir.clone(),
        fix: true,
        hub: true,
        json: false,
    })
    .unwrap();
    assert_eq!(fixed.exit_code, 0, "stdout: {}", fixed.stdout);
    assert!(fixed.stdout.contains("Applied 1 automatic color fix"));
    assert!(fixed.stdout.contains("seed.foreground: #1a1820 -> "));

    // 3. Build .irori-pack.zip and verify check on the built archive succeeds.
    let zip_out = tmp.path().join("ember.irori-pack.zip");
    let built = handle_pack_build(&PackBuildOptions {
        source_dir: hub_dir,
        output: Some(zip_out.clone()),
    })
    .unwrap();
    assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);
    assert!(zip_out.is_file());

    let zip_check = handle_pack_check(&PackCheckOptions {
        target: zip_out,
        fix: false,
        hub: true,
        json: true,
    })
    .unwrap();
    assert_eq!(zip_check.exit_code, 0);
}

#[test]
fn code_starter_scaffolds_pack_ts_dts_and_tsconfig_without_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("neon-orbit");
    let opts = PackNewOptions {
        dir: dir.clone(),
        name: Some("Neon Orbit".into()),
        id: Some("studio.neon-orbit".into()),
        author: Some("Irori".into()),
    };
    let out = create_code_starter(&opts, ValidationProfile::HubStrict).unwrap();
    assert_eq!(out.exit_code, 0);
    assert!(dir.join("pack.ts").is_file());
    assert!(dir.join("tsconfig.json").is_file());
    assert_eq!(
        std::fs::read_to_string(dir.join("irori-pack.d.ts")).unwrap(),
        irori_pack_scenes::IRORI_PACK_DTS
    );
    let pack_ts = std::fs::read_to_string(dir.join("pack.ts")).unwrap();
    assert!(pack_ts.contains("studio.neon-orbit"));
    assert!(pack_ts.contains("Neon Orbit"));
    assert!(pack_ts.contains("virtualOrbit"));
    assert!(pack_ts.contains(r#"from "./irori-pack";"#));

    // Refuses to overwrite existing project files.
    assert!(create_code_starter(&opts, ValidationProfile::HubStrict).is_err());

    // Local draft omits id and version.
    let draft_dir = tmp.path().join("sketch-code");
    let draft_out = create_code_starter(
        &PackNewOptions {
            dir: draft_dir.clone(),
            name: Some("Sketch".into()),
            id: None,
            author: None,
        },
        ValidationProfile::LocalDraft,
    )
    .unwrap();
    assert_eq!(draft_out.exit_code, 0);
    let draft_ts = std::fs::read_to_string(draft_dir.join("pack.ts")).unwrap();
    assert!(!draft_ts.contains("\n  version:"));
    assert!(!draft_ts.contains("\n  id:"));
}

#[test]
fn jsonc_multi_file_project_passes_check_and_build_excluding_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("multi-jsonc");
    std::fs::create_dir_all(src.join("scenes")).unwrap();
    std::fs::write(
        src.join("scenes/library.jsonc"),
        r#"{
            // Multi-file v2 scene included from manifest.jsonc
            "composition": {
                "version": 2,
                "root": {
                    "id": "stage",
                    "kind": "stack",
                    "layers": [
                        { "id": "bg", "kind": "artwork", "source": "game.hero" },
                        { "id": "orbit", "kind": "virtual_orbit" },
                    ],
                },
            },
        }"#,
    )
    .unwrap();
    std::fs::write(
        src.join("manifest.jsonc"),
        r##"{
            // Root pack manifest with comments and trailing commas
            "manifest_version": 2,
            "id": "community.jsonc-demo",
            "version": "1.0.0",
            "name": "JSONC Demo",
            "targets": ["desktop", "bigpicture"],
            "seed": {
                "background": "#0d1117",
                "surface": "#161d29",
                "foreground": "#eef4fb",
                "accent": "#4fd1c5",
            },
            "scenes": {
                "desktop.library": { "$include": "./scenes/library.jsonc" },
            },
        }"##,
    )
    .unwrap();

    let checked = handle_pack_check(&PackCheckOptions {
        target: src.clone(),
        fix: false,
        hub: true,
        json: false,
    })
    .unwrap();
    assert_eq!(checked.exit_code, 0, "stdout: {}", checked.stdout);

    let zip_out = tmp.path().join("jsonc-demo.irori-pack.zip");
    let built = handle_pack_build(&PackBuildOptions {
        source_dir: src,
        output: Some(zip_out.clone()),
    })
    .unwrap();
    assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);

    let zip_file = std::fs::File::open(&zip_out).unwrap();
    let mut zip = zip::ZipArchive::new(zip_file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    assert!(names.contains(&"manifest.json".to_string()));
    assert!(!names.iter().any(|n| n.ends_with(".jsonc")));

    let zip_check = handle_pack_check(&PackCheckOptions {
        target: zip_out,
        fix: false,
        hub: true,
        json: false,
    })
    .unwrap();
    assert_eq!(zip_check.exit_code, 0, "stdout: {}", zip_check.stdout);
}

#[test]
fn pack_check_fix_does_not_mutate_jsonc_project_and_explains_manual_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("low-contrast-jsonc");
    std::fs::create_dir_all(&src).unwrap();
    let stale_json = r#"{"manifest_version":2,"name":"Stale"}"#;
    std::fs::write(src.join("manifest.json"), stale_json).unwrap();
    std::fs::write(
        src.join("manifest.jsonc"),
        r##"{
            // Intentionally low contrast foreground on dark background
            "manifest_version": 2,
            "name": "Low Contrast JSONC",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#1a1720",
                "accent": "#ff6b2c",
            },
        }"##,
    )
    .unwrap();

    let checked = handle_pack_check(&PackCheckOptions {
        target: src.clone(),
        fix: true,
        hub: false,
        json: false,
    })
    .unwrap();
    assert_eq!(checked.exit_code, 1);
    assert!(
        checked
            .stdout
            .contains("--fix only edits single-file manifest.json projects"),
        "expected manual-edit note in stdout: {}",
        checked.stdout
    );
    assert_eq!(
        std::fs::read_to_string(src.join("manifest.json")).unwrap(),
        stale_json,
        "stale manifest.json must never be mutated in a JSONC/code project"
    );
}
