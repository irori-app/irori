use std::sync::Arc;

use serde_json::json;

use super::*;

#[test]
fn built_in_manifests_parse_and_validate() {
    for (id, json) in crate::BUILT_IN {
        let m = EngineManifest::parse(json).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert_eq!(&m.id, id);
        assert!(!m.systems.is_empty(), "{id} plays no system");
        assert!(!m.exit_hotkey.is_empty(), "{id} has no exit hotkey");
        assert!(
            m.portable_layout.is_some() || !m.preserve_paths.is_empty(),
            "{id} must declare portableLayout or preservePaths to safeguard user data"
        );
    }
}

#[test]
fn rejects_unknown_options_in_templates() {
    let json = json!({
        "id": "x", "name": "X", "license": "MIT", "systems": ["nes"], "sources": [],
        "launch": {"args": [{"if": "nope", "args": ["-f"]}]}
    });
    let e = EngineManifest::parse(&json.to_string()).unwrap_err();
    assert!(format!("{e:#}").contains("unknown option nope"));
}

#[test]
fn option_values_fall_back_to_defaults_for_bad_values() {
    let m = EngineManifest::parse(crate::BUILT_IN[0].1).unwrap();
    let mut set = BTreeMap::new();
    set.insert("fullscreen".to_string(), json!("yes"));
    set.insert("video_driver".to_string(), json!("vulkan"));
    let values = m.option_values(&set);
    assert_eq!(values["fullscreen"], json!(true));
    assert_eq!(values["video_driver"], json!("vulkan"));
}

#[test]
fn merge_patch_merges_objects_and_removes_nulls() {
    let mut base = json!({"a": 1, "b": {"c": 2, "d": 3}});
    merge_patch(&mut base, &json!({"b": {"c": null, "e": 4}, "f": [1]}));
    assert_eq!(base, json!({"a": 1, "b": {"d": 3, "e": 4}, "f": [1]}));
}

#[test]
fn visibility_checks_host_and_other_option() {
    let v = Visibility {
        hosts: vec![Os::Linux],
        option: Some("fullscreen".into()),
        is: Some(json!(true)),
    };
    let mut values = BTreeMap::new();
    values.insert("fullscreen".to_string(), json!(true));
    assert!(v.visible(Os::Linux, &values));
    assert!(!v.visible(Os::Macos, &values));
    values.insert("fullscreen".to_string(), json!(false));
    assert!(!v.visible(Os::Linux, &values));
}

#[test]
fn closed_source_flag_and_license_detection() {
    let bigpemu = EngineManifest::parse(
        &json!({
            "id": "bigpemu",
            "name": "BigPEmu",
            "license": "Freeware",
            "closedSource": true,
            "systems": ["jaguar"],
            "sources": []
        })
        .to_string(),
    )
    .unwrap();
    assert!(bigpemu.closed_source);
    assert!(bigpemu.is_closed_source());

    let _ = crate::test_root("closed-source");
    // DREAMM declares "Freeware" without closedSource flag: still closed-source.
    let dreamm = crate::engine("dreamm").unwrap();
    assert!(dreamm.is_closed_source());
    // DuckStation is source-available (CC-BY-NC-ND-4.0), not closed-source.
    let duck = crate::engine("duckstation").unwrap();
    assert!(!duck.closed_source);
    assert!(!duck.is_closed_source());
}

#[test]
fn validates_bios_layout_paths_and_patterns() {
    let good = EngineManifest::parse(
        &json!({
            "id": "ares",
            "name": "ares",
            "license": "ISC",
            "systems": ["segacd"],
            "sources": [],
            "flatpakBiosDir": "{flatpak_data}/ares/Firmware",
            "biosLayout": {
                "ignoreSystemSubdir": true,
                "systemSubdirs": { "segacd": "Mega CD", "naomi": "" },
                "fileNames": { "bios_CD_U.bin": "bios.us.rom" }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert!(good.bios_layout.ignore_system_subdir);
    assert_eq!(
        good.bios_layout.file_name_for("BIOS_CD_U.BIN"),
        Some("bios.us.rom")
    );

    for bad_layout in [
        json!({ "systemSubdirs": { "segacd": "../escape" } }),
        json!({ "systemSubdirs": { "segacd": "/abs" } }),
        json!({ "fileNames": { "a.bin": "" } }),
        json!({ "fileNames": { "a.bin": "sub\\bad.bin" } }),
        json!({ "systemBios": { "ps2": { "rule": "anyOf", "files": [{ "name": "../escape.bin" }] } } }),
        json!({ "systemBios": { "ps2": { "rule": "anyOf", "files": [{ "name": "/abs/bios.bin" }] } } }),
        json!({ "systemBios": { "ps2": { "rule": "anyOf", "files": [{ "name": "x", "pattern": "[" }] } } }),
    ] {
        let doc = json!({
            "id": "bad",
            "name": "Bad",
            "license": "MIT",
            "systems": ["segacd"],
            "sources": [],
            "biosLayout": bad_layout
        });
        assert!(
            EngineManifest::parse(&doc.to_string()).is_err(),
            "expected rejection for {bad_layout}"
        );
    }
}

#[test]
fn default_choice_skips_uninstallable_lead_engine_for_new_users() {
    let flatpak_only = Arc::new(
        EngineManifest::parse(
            &json!({
                "id": "lead-fp",
                "name": "Lead FP",
                "license": "GPL-2.0-only",
                "systems": ["saturn"],
                "sources": [
                    { "type": "flatpak", "id": "org.example.Lead" },
                    { "type": "path", "names": ["lead"] }
                ]
            })
            .to_string(),
        )
        .unwrap(),
    );
    let managed = Arc::new(
        EngineManifest::parse(
            &json!({
                "id": "fallback-ra",
                "name": "Fallback RA",
                "license": "GPL-3.0-or-later",
                "systems": ["saturn"],
                "sources": [{
                    "type": "github",
                    "repo": "example/ra",
                    "assets": {
                        "linux-x86_64": "^ra\\.AppImage$",
                        "macos-aarch64": "^ra\\.dmg$"
                    }
                }]
            })
            .to_string(),
        )
        .unwrap(),
    );
    let choices = vec![
        crate::EngineRef::parse("lead-fp").unwrap(),
        crate::EngineRef::parse("fallback-ra").unwrap(),
    ];
    let lookup = |id: &str| match id {
        "lead-fp" => Some(flatpak_only.clone()),
        "fallback-ra" => Some(managed.clone()),
        _ => None,
    };
    let linux = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let macos = Host {
        os: Os::Macos,
        arch: "aarch64",
    };

    // On Linux WITH Flatpak, lead-fp is 1-click installable -> picked.
    assert_eq!(
        crate::pick_default_choice(&choices, linux, true, |_| false, lookup),
        Some(choices[0].clone())
    );
    // On Linux WITHOUT Flatpak, lead-fp is uninstallable -> skips to fallback-ra.
    assert_eq!(
        crate::pick_default_choice(&choices, linux, false, |_| false, lookup),
        Some(choices[1].clone())
    );
    // On macOS, lead-fp is uninstallable -> skips to fallback-ra.
    assert_eq!(
        crate::pick_default_choice(&choices, macos, false, |_| false, lookup),
        Some(choices[1].clone())
    );
    // If lead-fp IS already installed (e.g. via PATH), it wins even without Flatpak.
    assert_eq!(
        crate::pick_default_choice(&choices, linux, false, |c| c.engine == "lead-fp", lookup),
        Some(choices[0].clone())
    );
}

#[test]
fn default_choice_falls_back_to_installed_engine_when_saved_choice_is_missing() {
    let _ = crate::test_root("default-choice-fallback");
    let win = Host {
        os: Os::Windows,
        arch: "x86_64",
    };
    // Saved choice is NOT installed, while another choice for `psx` IS installed:
    // default_choice_for_host must pick the installed one instead of demanding an install.
    let picked = crate::default_choice_for_host("psx", Some("duckstation"), win, false, |c| {
        c.engine == "retroarch" && c.core.as_deref() == Some("swanstation")
    });
    assert_eq!(
        picked.map(|c| c.to_string()).as_deref(),
        Some("retroarch:swanstation")
    );
    // When NOTHING is installed, the saved choice is still preserved.
    let kept = crate::default_choice_for_host("psx", Some("duckstation"), win, false, |_| false);
    assert_eq!(kept.map(|c| c.to_string()).as_deref(), Some("duckstation"));
}

#[test]
fn recommendation_reason_and_recommended_systems_helpers() {
    let _ = crate::test_root("rec-reason");
    let parsed: crate::RecommendationReason = serde_json::from_str("\"accuracy\"").unwrap();
    assert_eq!(parsed, crate::RecommendationReason::Accuracy);
    assert!(!parsed.is_default());
    assert!(crate::RecommendationReason::Default.is_default());

    let linux = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let duck = crate::engine("duckstation").unwrap();
    let rec_ids: Vec<&str> = duck
        .recommended_systems_for(linux, false)
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(rec_ids, ["psx"]);

    let psx = crate::systems::get("psx").unwrap();
    assert_eq!(
        psx.recommended_engine_for(linux, false)
            .map(|r| r.to_string())
            .as_deref(),
        Some("duckstation")
    );
    assert_eq!(
        psx.recommendation_reason_for(&crate::EngineRef::parse("duckstation").unwrap()),
        crate::RecommendationReason::Default
    );
}

#[test]
fn validates_gitlab_forgejo_channels_https_and_tag_patterns() {
    let valid_gl = EngineManifest::parse(
        &json!({
            "id": "gl-emu",
            "name": "GL Emu",
            "license": "GPL-3.0-only",
            "homepage": "https://gitlab.com/team/gl-emu",
            "trackOnly": true,
            "systems": ["psx"],
            "sources": [{
                "type": "gitlab",
                "project": "team/sub/gl-emu",
                "channel": "prerelease",
                "tagPattern": "^v\\d+\\.\\d+",
                "checksums": "^SHA256SUMS$",
                "assets": { "linux-x86_64": "^gl-emu\\.AppImage$" }
            }]
        })
        .to_string(),
    )
    .unwrap();
    assert!(valid_gl.track_only);
    assert!(valid_gl.sources[0].is_managed());
    assert!(valid_gl.downloadable_on(Host {
        os: Os::Linux,
        arch: "x86_64"
    }));

    let valid_fj = EngineManifest::parse(
        &json!({
            "id": "fj-emu",
            "name": "FJ Emu",
            "license": "MIT",
            "systems": ["nes"],
            "sources": [{
                "type": "forgejo",
                "host": "codeberg.org",
                "repo": "team/fj-emu",
                "channel": "rolling",
                "tagPattern": "^continuous$",
                "assets": { "linux-x86_64": "^fj\\.tar\\.gz$" }
            }]
        })
        .to_string(),
    )
    .unwrap();
    assert!(valid_fj.sources[0].is_managed());

    // Reject non-HTTPS URLs and invalid tagPattern regexes.
    for bad in [
        json!({
            "id": "bad-http-gl", "name": "Bad", "license": "MIT", "systems": ["nes"],
            "sources": [{
                "type": "gitlab", "host": "http://gitlab.com", "project": "a/b",
                "assets": { "linux-x86_64": "a" }
            }]
        }),
        json!({
            "id": "bad-http-fj", "name": "Bad", "license": "MIT", "systems": ["nes"],
            "sources": [{
                "type": "forgejo", "host": "http://codeberg.org", "repo": "a/b",
                "assets": { "linux-x86_64": "a" }
            }]
        }),
        json!({
            "id": "bad-tag-re", "name": "Bad", "license": "MIT", "systems": ["nes"],
            "sources": [{
                "type": "github", "repo": "a/b", "tagPattern": "[unclosed",
                "assets": { "linux-x86_64": "a" }
            }]
        }),
        json!({
            "id": "bad-page-http", "name": "Bad", "license": "MIT", "systems": ["nes"],
            "sources": [{
                "type": "page", "url": "http://example.org/dl",
                "assets": { "linux-x86_64": "a" }
            }]
        }),
    ] {
        assert!(
            EngineManifest::parse(&bad.to_string()).is_err(),
            "expected validation error for {bad}"
        );
    }
}
