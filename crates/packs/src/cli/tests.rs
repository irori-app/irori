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
