use super::*;
use crate::composition::{PackComposition, PackSlotKind};
use irori_core::settings::{PackLayoutPrefs, PackSlotsPrefs};
use serde_json::json;
use std::fs;

fn sample() -> Value {
    serde_json::from_str(include_str!("../examples/aurora/manifest.json")).unwrap()
}

#[test]
fn all_destinations_apply_in_composition_without_mutating_the_original() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("packs/community.aurora");
    fs::create_dir_all(&dir).unwrap();
    let bytes = serde_json::to_vec(&sample()).unwrap();
    fs::write(dir.join("manifest.json"), &bytes).unwrap();
    let slots = PackSlotsPrefs {
        primary_pack: Some("community.aurora".into()),
        ..Default::default()
    };
    let service = PacksService::new(root.path().join("packs"));
    let revision = service.composition_revision();
    let snapshot = service.inventory();
    let original = &snapshot.entries()[0].manifest;
    let initial = PackComposition::saved(&service, &slots)
        .get(PackSlotKind::Desktop)
        .unwrap()
        .manifest;
    assert_eq!(initial.seed.unwrap().accent, "#7fe8dc");
    assert_eq!(original.seed.as_ref().unwrap().accent, "#ff6b2c");
    for (key, value) in [
        ("pop", json!(5)),
        ("round", json!(14)),
        ("accent", json!("#abcdef")),
        ("art", json!(true)),
        ("home", json!("compact")),
        ("size", json!("compact")),
    ] {
        service.change_option(original, key, Some(value)).unwrap();
    }
    assert!(Arc::ptr_eq(&snapshot, &service.inventory()));
    assert_ne!(service.composition_revision(), revision);
    let restarted = PacksService::new(root.path().join("packs"));
    restarted.start_dev_watch(&dir).unwrap();
    for view in [
        PackComposition::saved(&restarted, &slots),
        PackComposition::active(&restarted, &slots),
    ] {
        let desktop = view.get(PackSlotKind::Desktop).unwrap().manifest;
        assert_eq!(desktop.seed.unwrap().accent, "#abcdef");
        let resolved = crate::layout::DesktopLayout::from_config(desktop.desktop.as_ref().unwrap());
        assert_eq!(resolved.lift, Some(5.));
        assert_eq!(resolved.radius, Some(14.));
        assert_eq!(
            resolved.density,
            Some(irori_core::settings::Density::Compact)
        );
        assert!(
            resolved
                .permitted(PackLayoutPrefs::default())
                .lift
                .is_none()
        );
        let tv = view
            .get(PackSlotKind::BigPicture)
            .unwrap()
            .manifest
            .bigpicture
            .unwrap();
        assert_eq!(tv.layout_preset.as_deref(), Some("compact"));
        assert_eq!(tv.auto_accent, Some(BpAutoAccent::AccentOnly));
    }
    assert_eq!(fs::read(dir.join("manifest.json")).unwrap(), bytes);
    assert_eq!(dir.read_dir().unwrap().count(), 1);
}

#[test]
fn invalid_defaults_or_missing_surfaces_are_rejected() {
    for (pointer, value) in [
        ("/targets", json!(["desktop"])),
        ("/manifest_version", json!(1)),
        ("/options/fields/0/control/max", json!(7)),
        ("/options/fields/2/control/default", json!("red")),
        (
            "/options/fields/4/control/choices/1/value",
            json!("missing"),
        ),
    ] {
        let mut v = sample();
        *v.pointer_mut(pointer).unwrap() = value;
        assert!(
            PackManifest::parse_bytes(&serde_json::to_vec(&v).unwrap()).is_err(),
            "{pointer}"
        );
    }
}

#[test]
fn replacing_a_pack_cancels_a_pending_draft() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("packs/community.aurora");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&sample()).unwrap(),
    )
    .unwrap();
    let service = PacksService::new(root.path().join("packs"));
    let snapshot = service.inventory();
    let entry = &snapshot.entries()[0].manifest;
    let edits = [("pop".into(), Some(json!(5)))].into();
    service
        .save_options(snapshot.revision(), &entry.id, &edits)
        .unwrap();
    service.invalidate_inventory();
    let changes = [("pop".into(), None)].into();
    assert!(
        service
            .save_options(snapshot.revision(), &entry.id, &changes)
            .is_err()
    );
    assert_eq!(
        service
            .load_options(entry)
            .unwrap()
            .get(&entry.options.as_ref().unwrap().fields[0]),
        5
    );
}
