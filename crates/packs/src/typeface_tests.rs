use super::*;
use crate::font_guard::test_helpers::minimal_ttf;

fn fixture() -> (tempfile::TempDir, PackManifest, DiscoveredAssets) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("fonts")).unwrap();
    for name in ["Lantern", "Hearth"] {
        std::fs::write(
            tmp.path().join(format!("fonts/{name}.ttf")),
            minimal_ttf(name),
        )
        .unwrap();
    }
    let manifest = serde_json::from_value(serde_json::json!({
        "manifest_version":2,"name":"Hearth","id":"community.hearth","version":"1.0.0",
        "assets":{"fonts":["fonts/Lantern.ttf"]},"bigpicture":{"font":"Hearth"}
    }))
    .unwrap();
    let assets = DiscoveredAssets {
        fonts: vec!["fonts/Hearth.ttf".into(), "fonts/Lantern.ttf".into()],
        ..Default::default()
    };
    (tmp, manifest, assets)
}

#[test]
fn typeface_selection_is_stable_bounded_and_deduplicated() {
    let (tmp, manifest, assets) = fixture();
    let desktop = prepare(tmp.path(), &manifest, &assets, false).unwrap();
    let tv = prepare(tmp.path(), &manifest, &assets, true).unwrap();
    let mut budget = FontSessionBudget::new();
    let mut changed = minimal_ttf("Lantern");
    changed.push(0);
    std::fs::write(tmp.path().join("fonts/Lantern.ttf"), changed).unwrap();
    let later = prepare(tmp.path(), &manifest, &assets, false).unwrap();
    drop(tmp);
    assert_eq!(
        desktop.activate(&mut budget, &["Lantern".into()], |_| panic!()),
        Status::Unavailable
    );
    assert_eq!(
        desktop.activate(&mut budget, &[], |_| anyhow::bail!("platform failed")),
        Status::Unavailable
    );
    assert_eq!(budget.used_bytes(), 0);
    assert_eq!(
        desktop.activate(&mut budget, &[], |data| {
            assert_eq!(data, minimal_ttf("Lantern"));
            Ok(())
        }),
        Status::Active("Lantern".into())
    );
    assert_eq!(
        desktop.activate(&mut budget, &[], |_| panic!()),
        Status::Active("Lantern".into())
    );
    assert_eq!(
        tv.activate(&mut budget, &[], |_| Ok(())),
        Status::Active("Hearth".into())
    );
    assert_eq!(
        later.activate(&mut budget, &[], |_| panic!()),
        Status::Restart
    );
    assert_eq!(
        budget.used_bytes(),
        minimal_ttf("Lantern").len() + minimal_ttf("Hearth").len()
    );
}

#[test]
fn missing_and_builtin_selections_never_register_a_file() {
    let (tmp, mut manifest, assets) = fixture();
    let mut budget = FontSessionBudget::new();
    for (font, status) in [
        ("Unknown", Status::Unavailable),
        ("mono", Status::Builtin("mono".into())),
    ] {
        manifest.bigpicture.as_mut().unwrap().font = Some(font.into());
        let request = prepare(tmp.path(), &manifest, &assets, true).unwrap();
        assert_eq!(request.activate(&mut budget, &[], |_| panic!()), status);
    }
    manifest.assets.fonts.push("../outside.ttf".into());
    assert!(prepare(tmp.path(), &manifest, &assets, true).is_err());
}

#[cfg(unix)]
#[test]
fn typeface_refuses_a_linked_parent_even_for_valid_font_bytes() {
    let (tmp, m, assets) = fixture();
    let fonts = tmp.path().join("fonts");
    let other = tmp.path().join("renamed");
    std::fs::rename(&fonts, &other).unwrap();
    std::os::unix::fs::symlink(other, fonts).unwrap();
    assert!(prepare(tmp.path(), &m, &assets, false).is_err());
}

#[test]
fn missing_font_blocks_only_required_choices_and_invalid_files_always_fail() {
    use crate::{ValidationProfile, validate::validate_pack_dir};
    let (tmp, _, _) = fixture();
    let mut doc = serde_json::json!({
        "manifest_version":2, "name":"Hearth", "id":"community.hearth", "version":"1.0.0",
        "bigpicture":{"font":"Unknown"}
    });
    let check = |doc: &serde_json::Value| {
        std::fs::write(tmp.path().join("manifest.json"), doc.to_string()).unwrap();
        validate_pack_dir(tmp.path(), ValidationProfile::LocalDraft)
    };
    let optional = check(&doc);
    assert!(
        optional.is_ok()
            && optional
                .diagnostics
                .iter()
                .any(|d| d.code == "font.missing"),
        "{optional:?}"
    );
    doc["requires_features"] = serde_json::json!(["bigpicture.font"]);
    assert!(!check(&doc).is_ok());
    doc["bigpicture"]["font"] = serde_json::json!("fonts/Lantern.ttf");
    assert!(check(&doc).is_ok());
    std::fs::write(tmp.path().join("fonts/Lantern.ttf"), b"invalid").unwrap();
    let broken = check(&doc);
    assert!(!broken.is_ok() && broken.diagnostics.iter().any(|d| d.code == "font.invalid"));
}
