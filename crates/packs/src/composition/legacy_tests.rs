use super::*;
use crate::{ValidationProfile, validate_pack_dir};
use std::fs;

const DESK: &str = r##"{"background":"#121216","foreground":"#F2F2F7","accent":"#5DA9FF"}"##;
const TV: &str = r##"{"colors":{"surface":"#200F16","text":"#FFF0EF","accent":"#FF9966","highlight":"#51EECC"}}"##;
const MANIFEST: &str = r#"{
    "manifest_version":1,"id":"community.midnight","name":"Midnight","version":"1.0.0",
    "targets":["desktop","bigpicture"],
    "desktop":{"palette":"desktop/palette.json"},"bigpicture":{"theme":"bigpicture/theme.json"}
}"#;

fn example(root: &Path) -> (PacksService, PathBuf, PackSlotsPrefs) {
    let dir = root.join("community.midnight");
    for (name, content) in [
        ("desktop/palette.json", DESK),
        ("bigpicture/theme.json", TV),
        ("manifest.json", MANIFEST),
    ] {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    let slots = PackSlotsPrefs {
        primary_pack: Some("community.midnight".into()),
        ..Default::default()
    };
    (PacksService::new(root.into()), dir, slots)
}

fn assert_palettes(view: &PackComposition<'_>) {
    let desk = view.get(PackSlotKind::Desktop).unwrap();
    let seed = desk
        .manifest
        .seed
        .as_ref()
        .expect("external desktop palette");
    assert_eq!(seed.accent, "#5DA9FF");
    assert_eq!(seed.background, seed.surface);
    let tv = view.get(PackSlotKind::BigPicture).unwrap();
    let seed = tv
        .manifest
        .bigpicture_seed()
        .expect("external Big Screen theme");
    assert_eq!(seed.background, "#200F16");
    assert_eq!(seed.foreground, "#FFF0EF");
    assert_eq!(seed.highlight.as_deref(), Some("#51EECC"));
    assert!(tv.manifest.seed.is_none());
    let icons = view.get(PackSlotKind::Icon).unwrap();
    assert!(icons.manifest.seed.is_none());
    assert!(icons.manifest.bigpicture_seed().is_none());
}

#[test]
fn external_palettes_apply_in_development_after_install_and_on_restart() {
    let temp = tempfile::tempdir().unwrap();
    let (_, source, slots) = example(&temp.path().join("src"));
    let root = temp.path().join("installed");
    let svc = PacksService::new(root.clone());
    svc.start_dev_watch(&source).unwrap();
    assert_palettes(&PackComposition::candidate(&svc, &Default::default()));
    assert!(svc.stop_dev_watch());
    let archive = temp.path().join("test.irori-pack.zip");
    crate::build_pack_archive(&source, &archive).unwrap();
    crate::install_pack_archive(&archive, &root).unwrap();
    svc.invalidate_inventory();
    assert_palettes(&PackComposition::active(&svc, &slots));
    assert_palettes(&PackComposition::saved(&PacksService::new(root), &slots));
    assert_eq!(
        fs::read_to_string(source.join("manifest.json")).unwrap(),
        MANIFEST
    );
    assert_eq!(
        fs::read_to_string(source.join("desktop/palette.json")).unwrap(),
        DESK
    );
}

#[test]
fn external_palettes_cached_by_revision_and_kept_out_of_raw_manifests() {
    let temp = tempfile::tempdir().unwrap();
    let (svc, dir, slots) = example(temp.path());
    assert_palettes(&PackComposition::saved(&svc, &slots));
    fs::write(
        dir.join("desktop/palette.json"),
        DESK.replace("#5DA9FF", "#99FF55"),
    )
    .unwrap();
    assert_palettes(&PackComposition::saved(&svc, &slots));
    assert!(
        svc.inventory()
            .get("community.midnight")
            .unwrap()
            .manifest
            .seed
            .is_none()
    );
    svc.invalidate_inventory();
    let desktop = PackComposition::saved(&svc, &slots)
        .get(PackSlotKind::Desktop)
        .unwrap();
    assert_eq!(desktop.manifest.seed.unwrap().accent, "#99FF55");
}

#[test]
fn external_palettes_invalid_nested_colors_are_reported() {
    let temp = tempfile::tempdir().unwrap();
    let (_, dir, _) = example(temp.path());
    for value in ["not-a-color", "#200F16", "#FFFFFF02"] {
        fs::write(
            dir.join("bigpicture/theme.json"),
            TV.replace("#FFF0EF", value),
        )
        .unwrap();
        let report = validate_pack_dir(&dir, ValidationProfile::HubStrict);
        assert!(!report.is_ok(), "{value}: {report:?}");
    }
}

#[cfg(unix)]
#[test]
fn external_palettes_cannot_follow_a_linked_directory() {
    let temp = tempfile::tempdir().unwrap();
    let (svc, dir, slots) = example(temp.path());
    let moved = temp.path().join("outside");
    fs::rename(dir.join("desktop"), &moved).unwrap();
    std::os::unix::fs::symlink(moved, dir.join("desktop")).unwrap();
    let report = validate_pack_dir(&dir, ValidationProfile::HubStrict);
    assert!(!report.is_ok());
    let view = PackComposition::saved(&svc, &slots);
    assert!(
        view.get(PackSlotKind::Desktop)
            .and_then(|p| p.manifest.seed)
            .is_none()
    );
}

#[test]
fn external_palettes_can_repair_nested_text_explicitly_without_losing_extras() {
    let temp = tempfile::tempdir().unwrap();
    let (_, dir, _) = example(temp.path());
    let p = dir.join("bigpicture/theme.json");
    let raw = TV
        .replace("#FFF0EF", "#200F16")
        .replace("{\"colors\"", "{\"other\":42,\"colors\"");
    fs::write(&p, &raw).unwrap();
    let report = validate_pack_dir(&dir, ValidationProfile::HubStrict);
    assert_eq!(fs::read_to_string(&p).unwrap(), raw);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.field_path == "bigpicture/theme.json:colors.text" && d.fix.is_some())
    );
    assert_eq!(
        crate::validate::apply_fixes_to_pack_dir(&dir, &report.diagnostics).unwrap(),
        1
    );
    assert!(validate_pack_dir(&dir, ValidationProfile::HubStrict).is_ok());
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
    assert_eq!(saved["other"], 42);
    assert_ne!(saved["colors"]["text"], "#200F16");
    assert_eq!(
        fs::read_to_string(dir.join("manifest.json")).unwrap(),
        MANIFEST
    );
}

#[cfg(unix)]
#[test]
fn external_palettes_recheck_links_before_an_explicit_fix() {
    let temp = tempfile::tempdir().unwrap();
    let (_, dir, _) = example(temp.path());
    let low = DESK.replace("#F2F2F7", "#121216");
    fs::write(dir.join("desktop/palette.json"), &low).unwrap();
    let report = validate_pack_dir(&dir, ValidationProfile::HubStrict);
    assert!(report.diagnostics.iter().any(|d| d.fix.is_some()));
    let moved = temp.path().join("moved");
    fs::rename(dir.join("desktop"), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, dir.join("desktop")).unwrap();
    assert!(crate::validate::apply_fixes_to_pack_dir(&dir, &report.diagnostics).is_err());
    assert_eq!(fs::read_to_string(moved.join("palette.json")).unwrap(), low);
}

#[test]
fn external_palettes_inline_seeds_win_and_invalid_paths_stay_unread() {
    let temp = tempfile::tempdir().unwrap();
    let (svc, dir, slots) = example(temp.path());
    let mut saved: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    let mut inline: serde_json::Value = serde_json::from_str(DESK).unwrap();
    inline["surface"] = serde_json::json!("#24253f");
    inline["accent"] = serde_json::json!("#80ff80");
    saved["seed"] = inline;
    let path = dir.join("manifest.json");
    fs::write(&path, saved.to_string()).unwrap();
    let view = PackComposition::saved(&svc, &slots);
    for slot in [PackSlotKind::Desktop, PackSlotKind::BigPicture] {
        assert_eq!(
            view.get(slot)
                .unwrap()
                .manifest
                .bigpicture_seed()
                .unwrap()
                .accent,
            "#80ff80"
        );
    }
    saved["seed"] = serde_json::Value::Null;
    for invalid in [
        "../desktop/palette.json",
        "/temp/outside.json",
        "https://invalid.test/palette.json",
    ] {
        saved["desktop"]["palette"] = serde_json::json!(invalid);
        fs::write(&path, saved.to_string()).unwrap();
        assert!(!validate_pack_dir(&dir, ValidationProfile::HubStrict).is_ok());
    }
    fs::write(&path, MANIFEST).unwrap();
    let large = dir.join("desktop/palette.json");
    fs::write(&large, vec![b' '; crate::MAX_MANIFEST_BYTES + 1]).unwrap();
    assert!(!validate_pack_dir(&dir, ValidationProfile::HubStrict).is_ok());
}
