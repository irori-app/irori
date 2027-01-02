use super::*;

#[test]
fn resolves_game_fields_without_js_and_caps_at_eight() {
    let mut data = BTreeMap::new();
    let mut ext = BTreeMap::new();
    ext.insert("points".into(), serde_json::json!(12345));
    ext.insert("tip".into(), serde_json::json!("Mastery progress"));
    data.insert("community.ra".into(), ext);
    let specs: Vec<_> = (0..10)
        .map(|i| GameFieldSpec {
            ext_id: "community.ra".into(),
            id: format!("f{i}"),
            label: format!("Field {i}"),
            data_key: "points".into(),
            surface: "quick_facts".into(),
            format: Some("grouped".into()),
            tone: None,
            tooltip_from: Some("tip".into()),
            command: None,
        })
        .collect();
    let resolved = resolve_game_fields(&specs, &data, "quick_facts");
    assert_eq!(resolved.len(), MAX_GAME_FIELDS);
    assert_eq!(resolved[0].value, "12,345");
    assert_eq!(resolved[0].tooltip.as_deref(), Some("Mastery progress"));
}

#[test]
fn view_and_info_privacy_hide_other_exts_and_search_text() {
    let v = sanitize_view_for_ext(
        "community.a",
        "grid",
        Some("ext-sort"),
        Some("community.b"),
        Some("ext-filter"),
        Some("community.a"),
        2,
    );
    assert_eq!(v["sort"], Value::Null);
    assert_eq!(v["filter"], Value::String("ext-filter".into()));
    assert!(v.get("search").is_none());
    assert!(v.get("showHidden").is_none());

    let info = build_sanitized_app_info(
        "community.a",
        &AppInfoSnapshot {
            version: "1.7.1",
            language: "en",
            mode: "desktop",
            scheme: "dark",
            os: "linux",
            active_route: "ext:community.b:dash",
            active_ext_route_owner: Some("community.b"),
        },
    );
    assert_eq!(info["route"], Value::String("extension".into()));
    assert!(validate_run_action("game.play").is_err());
    assert!(validate_run_action("library.refresh").is_ok());
}

#[test]
fn hide_policy_protects_core_surfaces_and_moments_preflight_is_zero_cost() {
    let recovered = HashSet::new();
    assert!(!may_hide_surface("library", &recovered));
    assert!(!may_hide_surface("settings", &recovered));
    assert!(!may_hide_surface("addons", &recovered));
    assert!(may_hide_surface("stats", &recovered));

    let cand = MomentCandidate {
        ext_id: "community.boot".into(),
        on: "boot".into(),
        surface: "overlay".into(),
        modes: vec!["desktop".into()],
        when_setting: Some("show_intro".into()),
    };
    let enabled = HashSet::from(["community.boot".to_owned()]);
    let settings = BTreeMap::new();
    assert!(
        preflight_moments(
            std::slice::from_ref(&cand),
            &enabled,
            &settings,
            "boot",
            "desktop",
            false
        )
        .is_empty()
    );
    assert!(
        preflight_moments(
            std::slice::from_ref(&cand),
            &enabled,
            &settings,
            "boot",
            "desktop",
            true
        )
        .is_empty()
    );
    let mut settings_on = BTreeMap::new();
    settings_on.insert(
        "community.boot".into(),
        BTreeMap::from([("show_intro".into(), Value::Bool(true))]),
    );
    assert_eq!(
        preflight_moments(&[cand], &enabled, &settings_on, "boot", "desktop", false).len(),
        1
    );
}
