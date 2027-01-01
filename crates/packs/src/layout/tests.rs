use super::*;
#[test]
fn requiring_focus_color_checks_the_requested_seed() {
    let mut pack: PackManifest = serde_json::from_value(serde_json::json!({
        "manifest_version":2, "name":"Glow", "targets":["bigpicture"],
        "id":"demo.glow","version":"1.0.0",
        "seed":{"background":"#171419","surface":"#302432","foreground":"#fffaff",
            "accent":"#ffa155","highlight":"#51eeb5"},
        "requires_features":["seed.highlight"]
    }))
    .unwrap();
    check_requirements(&pack).unwrap();
    pack.extra.insert(
        "requires_features".into(),
        serde_json::json!(["bigpicture.seed.highlight"]),
    );
    assert!(check_requirements(&pack).is_err());
    let mut independent = crate::BigPicturePackConfig {
        seed: pack.seed.take(),
        ..Default::default()
    };
    pack.bigpicture = Some(independent.clone());
    check_requirements(&pack).unwrap();
    independent.seed.as_mut().unwrap().highlight = None;
    pack.bigpicture = Some(independent);
    assert!(check_requirements(&pack).is_err());
}

#[test]
fn required_features_and_optional_unknowns_have_distinct_outcomes() {
    let mut m: PackManifest=serde_json::from_str(r#"{
        "manifest_version":2, "name":"Demo", "targets":["desktop"],"id":"demo.name","version":"1.0.0",
        "desktop":{"card":{"density":"compact","radius":28,"future_style":{"tone":7}},"layout":{"card_density":"spacious","sidebar_style":"wide"}},
        "requires_features":["desktop.card.density"],"future_key":true
    }"#).unwrap();
    check_requirements(&m).unwrap();
    let layout = DesktopLayout::from_config(m.desktop.as_ref().unwrap());
    assert_eq!(layout.density, Some(Density::Compact));
    assert_eq!(layout.radius, Some(24.));
    assert_eq!(layout.sidebar_rem, Some(16.));
    assert_eq!(
        layout.permitted(Default::default()),
        DesktopLayout::default()
    );
    let mut out = vec![];
    diagnose(&m, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].field_path, "desktop.card.radius");
    let mut editable = m.clone();
    editable
        .desktop
        .as_mut()
        .unwrap()
        .card
        .as_mut()
        .unwrap()
        .radius = Some(8.);
    let saved = serde_json::to_value(editable).unwrap();
    assert_eq!(saved["desktop"]["card"]["future_style"]["tone"], 7);
    assert_eq!(saved["future_key"], true);
    for value in [
        serde_json::json!(["desktop.card.radius"]),
        serde_json::json!(["unknown"]),
        serde_json::json!(["desktop.card.hover_lift"]),
        serde_json::json!(42),
    ] {
        m.extra.insert("requires_features".into(), value);
        assert!(
            m.validate_for_profile(crate::ValidationProfile::HubStrict)
                .unwrap_err()
                .to_string()
                .contains("requires_features")
        );
    }
}
