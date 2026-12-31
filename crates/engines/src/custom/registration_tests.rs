//! Service-level preference round trips in temporary, offline registries.
use super::*;
use crate::catalog_sources::{
    ConflictPolicy, export_user_catalog, import_manifests, parse_import_json,
};
use crate::forges::probe::{build_source, parse_repo_url};
use crate::host::{Host, Os};
use crate::manifest::ReleaseChannel;
use irori_settings_schema::AppSettings;

#[test]
fn malformed_quotes_cannot_create_or_change_a_local_engine() {
    let dir = crate::test_root("invalid-args");
    let program = dir.join("synthetic-emu");
    std::fs::write(&program, b"fixture").unwrap();
    let mut local = CustomEngine {
        name: "Broken quotes".into(),
        program,
        systems: vec!["nes".into()],
        args: "--config \"not closed {rom}".into(),
        ..Default::default()
    };
    assert!(
        save(None, &local).is_err(),
        "invalid quoted argument was saved"
    );
    assert!(crate::engine("custom-broken-quotes").is_none());
    local.args = "{rom}".into();
    let id = save(None, &local).unwrap();
    local.args = "--profile=\"still open".into();
    assert!(save(Some(&id), &local).is_err());
    assert_eq!(args_line(&crate::engine(&id).unwrap().launch.args), "{rom}");
    remove(&id).unwrap();
}

#[test]
fn homonymous_executables_have_private_paths_and_distinct_launch_templates() {
    let root = crate::test_root("same-name");
    let mut ids = Vec::new();
    for (label, system) in [("A", "nes"), ("B", "gba")] {
        let program = root.join(format!("local-{label}"));
        std::fs::write(&program, b"fixture").unwrap();
        let d = CustomEngine {
            name: "Sample local".into(),
            program: program.clone(),
            systems: vec![system.into()],
            args: format!("--owner \"O'Brien {label}\" {{rom}}"),
            ..Default::default()
        };
        let id = save(None, &d).unwrap();
        let stored = crate::engine(&id).unwrap();
        assert_eq!(stored.systems, [system]);
        assert_eq!(args_line(&stored.launch.args), d.args);
        assert_eq!(crate::state::load().custom.get(&id), Some(&program));
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
    let exported = serde_json::to_string(&export_user_catalog(false)).unwrap();
    assert!(!exported.contains("local-A") && !exported.contains("local-B"));
    for id in ids {
        assert!(
            parse_import_json(&exported)
                .unwrap()
                .iter()
                .any(|m| m.id == id)
        );
        remove(&id).unwrap();
    }
}

#[test]
fn gitlab_nested_project_rejects_credentials_and_exports_rolling_source() {
    crate::test_root("gitlab-offline");
    let unsafe_url = "https://example:synthetic-secret@gitlab.com/org/group/emu";
    let err = parse_repo_url(unsafe_url).unwrap_err().to_string();
    assert!(!err.contains("synthetic-secret"));
    let repo = parse_repo_url("https://gitlab.com/org/group/emu/-/releases").unwrap();
    let host = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let pattern = r"^sample-.*\.zip$";
    let source = build_source(&repo, host, pattern.into(), ReleaseChannel::Rolling, None);
    let def = CustomEngine {
        name: "Nested GitLab".into(),
        systems: vec!["gba".into()],
        source: Some(source.clone()),
        preserve_paths: vec!["saves".into(), "profile/config".into()],
        track_only: true,
        ..Default::default()
    };
    let id = save(None, &def).unwrap();
    let exported = serde_json::to_string(&export_user_catalog(false)).unwrap();
    let engine = parse_import_json(&exported)
        .unwrap()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap();
    assert_eq!(engine.sources, [source]);
    assert_eq!(engine.preserve_paths, def.preserve_paths);
    assert!(engine.track_only);
    let Source::Gitlab {
        project,
        channel,
        assets,
        ..
    } = &engine.sources[0]
    else {
        panic!("GitLab source expected")
    };
    assert_eq!(project, "org/group/emu");
    assert_eq!(*channel, ReleaseChannel::Rolling);
    assert_eq!(assets["linux-x86_64"], pattern);
    remove(&id).unwrap();
}

#[test]
fn portable_one_program_rejects_absolute_preserve_and_can_be_adopted_after_cancel() {
    let dir = crate::test_root("single-portable").join("PCSX2");
    std::fs::create_dir_all(dir.join("memcards")).unwrap();
    std::fs::write(dir.join("pcsx2-qt.exe"), b"fixture").unwrap();
    std::fs::write(dir.join("portable.txt"), b"").unwrap();
    std::fs::write(dir.join("memcards/slot"), b"game").unwrap();
    let app = AppSettings::default();
    let inspect =
        || crate::portable::detect::detect_portable_in_dir_for(&dir, Os::Windows, &app).unwrap();
    let preview = inspect();
    assert_eq!(preview.engine_id, "pcsx2");
    assert!(
        preview
            .existing_protected
            .iter()
            .any(|s| s.eq_ignore_ascii_case("memcards"))
    );
    drop(preview);
    assert!(
        !crate::state::load()
            .external_portables
            .contains_key("pcsx2")
    );
    let detected = inspect();
    let adopt = |extra: &str| {
        crate::install::adopt_external_portable(
            &detected.engine_id,
            dir.clone(),
            detected.program.clone(),
            Some("1.2.3".into()),
            vec![extra.into()],
            &app,
        )
    };
    for invalid in ["/tmp/absolute", r"C:\Users\test", "../outside"] {
        assert!(
            adopt(invalid).is_err(),
            "unsafe preserve path accepted: {invalid}"
        );
        assert!(
            !crate::state::load()
                .external_portables
                .contains_key("pcsx2")
        );
    }
    adopt("memcards").unwrap();
    let saved = crate::state::load();
    let link = &saved.external_portables["pcsx2"];
    assert_eq!(link.dir, dir);
    assert_eq!(link.program, detected.program);
    assert_eq!(link.version.as_deref(), Some("1.2.3"));
    assert_eq!(link.extra_preserve, ["memcards"]);
    crate::install::detach_external_portable("pcsx2").unwrap();
    assert_eq!(std::fs::read(dir.join("memcards/slot")).unwrap(), b"game");
}

#[test]
fn catalog_validates_before_writes_and_keeps_the_first_duplicate() {
    crate::test_root("mixed-catalog");
    let def = CustomEngine {
        name: "First".into(),
        systems: vec!["nes".into()],
        ..Default::default()
    };
    let first = manifest("custom-sample-mixed", &def).unwrap();
    let mut bad = first.clone();
    bad.id = "custom-invalid".into();
    bad.systems = vec!["not-a-platform".into()];
    let mixed = serde_json::to_string(&[&first, &bad]).unwrap();
    assert!(parse_import_json(&mixed).is_err());
    assert!(import_manifests(vec![first.clone(), bad], ConflictPolicy::Skip).is_err());
    assert!(
        !file(&first.id).exists(),
        "mixed catalog left partial files"
    );
    let mut duplicate = first.clone();
    duplicate.name = "Second".into();
    let official = manifest("pcsx2", &def).unwrap();
    let valid = serde_json::to_string(&[&first, &duplicate, &official]).unwrap();
    let review = parse_import_json(&valid).unwrap();
    drop(review);
    assert!(!file(&first.id).exists());
    let report =
        import_manifests(parse_import_json(&valid).unwrap(), ConflictPolicy::Skip).unwrap();
    assert_eq!(report.imported, ["custom-sample-mixed"]);
    assert_eq!(report.skipped_existing, ["custom-sample-mixed"]);
    assert_eq!(report.skipped_official, ["pcsx2"]);
    let exports = export_user_catalog(false);
    assert_eq!(
        exports
            .engines
            .iter()
            .filter(|m| m.id == first.id)
            .collect::<Vec<_>>(),
        [&first]
    );
    assert_eq!(crate::engine("pcsx2").unwrap().name, "PCSX2");
    remove(&first.id).unwrap();
}

#[test]
fn valid_arguments_preserve_apostrophes_and_windows_paths() {
    let args =
        parse_args(r#"--user O'Brien --data "C:\My Saves\Andrew's" C:\Emu\saves {rom}"#).unwrap();
    assert_eq!(
        args,
        [
            "--user",
            "O'Brien",
            "--data",
            r"C:\My Saves\Andrew's",
            r"C:\Emu\saves",
            "{rom}"
        ]
    );
    let template: Vec<_> = args.iter().cloned().map(Arg::Plain).collect();
    assert_eq!(parse_args(&args_line(&template)).unwrap(), args);
    #[cfg(not(windows))]
    {
        assert!(parse_args("--user 'unfinished").is_err());
        assert_eq!(
            parse_args("--user 'two words'").unwrap(),
            ["--user", "two words"]
        );
    }
}

#[test]
fn catalog_source_validation_rejects_credentials_without_echoing_them() {
    for source in [
        serde_json::json!({"type":"gitlab","host":"https://dev:synthetic-secret@example.invalid","project":"org/team/emu","assets":{}}),
        serde_json::json!({"type":"github","repo":"dev:synthetic-secret@example/emu","assets":{}}),
        serde_json::json!({"type":"page","url":"https://dev:synthetic-secret@example.invalid/emu","assets":{}}),
    ] {
        let raw=serde_json::json!({"id":"fixture","name":"Fixture","license":"MIT","systems":["nes"],"sources":[source]}).to_string();
        let error = parse_import_json(&raw).expect_err("no embedded credentials");
        assert!(
            !format!("{error:#}").contains("synthetic-secret"),
            "credential must not be included in validation errors"
        );
    }
    assert!(parse_repo_url("dev:synthetic-secret@example/emu").is_err());
}
