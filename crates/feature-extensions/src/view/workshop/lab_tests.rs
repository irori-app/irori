use super::*;

#[test]
fn installation_preview_shows_only_fixture_titles_and_discards_arbitrary_keys() {
    let results = serde_json::json!({
        "collection.filter": [{"game_keys":["steam:3","steam:0","steam:999","private"]}],
        "unrelated": "/private"
    });
    let preview = super::super::fixture_summary(&results);
    assert!(preview.contains("Aurora") && preview.contains("Solstice"));
    assert!(!preview.contains("private") && !preview.contains("steam:"));
    assert!(!preview.contains("collection.filter"));
}

#[test]
fn share_does_not_copy_names_paths_or_payloads() {
    let input = serde_json::json!({"id":"name","ok":true,"results":"/private","expected":"name","error":"name"});
    let safe = super::sanitized(&input, "normal");
    assert!(!safe.contains("name") && !safe.contains("private"));
}

#[test]
#[ignore = "run alongside the packaged irori-ext-host helper"]
fn studio_runs_every_pick_on_disk_and_from_the_zip() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/official");
    let temp = tempfile::tempdir().unwrap();
    let mut projects: Vec<_> = std::fs::read_dir(base)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    projects.sort();
    assert!(projects.len() >= 20);
    for project in projects {
        let name = project.file_name().unwrap().to_str().unwrap();
        let zip = temp.path().join(format!("{name}.zip"));
        let lab = Lab::default();
        let before = lab.test(&project).unwrap();
        let result = lab.pack(&project, &zip).unwrap();
        assert!(result.archive.is_some());
        for sample in ["Demo", "80%"] {
            assert_eq!(
                before.display.contains(sample),
                result.display.contains(sample)
            );
        }
        assert!(!result.safe.contains(name));
        assert!(lab.pack(&project, &zip).is_err());
    }
}

#[test]
fn inspector_uses_measured_fields_and_handles_missing_process_statistics() {
    let r = Sample::from_report(
        &json!({"elapsed_ms":44,"inspector":{"calls":5,"script_bytes":99,
    "events":[{"event":"ui.slot","worker_rss_kib":1820,"elapsed_us":19,"result_bytes":22},
    {"event":"ui.action","worker_rss_kib":null}]}}),
    );
    assert_eq!(
        (r.calls, r.elapsed, r.bytes, r.rss),
        (5, 44, 99, Some(1820))
    );
    assert_eq!(r.timings[0], ("ui.slot".into(), 19, 22));
    assert!(Sample::from_report(&Value::Null).rss.is_none());
}
