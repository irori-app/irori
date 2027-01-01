use super::*;
use crate::composition::{PackComposition, PackSlotKind};
use irori_settings_schema::settings::{PackLayoutPrefs, PackSlotsPrefs};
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
            Some(irori_settings_schema::settings::Density::Compact)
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

#[derive(Default)]
struct ProfileStore(std::sync::Mutex<irori_settings_schema::settings::UiPrefs>);

impl crate::PackPreferences for ProfileStore {
    fn save_slots(&self, change: impl FnOnce(&mut PackSlotsPrefs)) -> Result<()> {
        change(&mut self.0.lock().unwrap().pack_slots);
        Ok(())
    }
}

impl crate::AppearancePreferences for ProfileStore {
    fn save_appearance(
        &self,
        change: impl FnOnce(&mut irori_settings_schema::settings::UiPrefs) -> Result<()>,
    ) -> Result<()> {
        let mut holder = self.0.lock().unwrap();
        let mut candidate = holder.clone();
        change(&mut candidate)?;
        *holder = candidate;
        Ok(())
    }
}

#[test]
fn profile_edits_inherit_shared_picks_without_mutating_them() {
    use irori_settings_schema::settings::ThemeProfile;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("packs");
    let dir = path.join("community.aurora");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&sample()).unwrap(),
    )
    .unwrap();
    let service = PacksService::new(path.clone());
    let inventory = service.inventory();
    let m = &inventory.entries()[0].manifest;
    let store = ProfileStore::default();
    let global = service
        .change_option(m, "accent", Some(json!("#abcdef")))
        .unwrap();
    let mut ui = store.0.lock().unwrap();
    ui.pack_slots.primary_pack = Some(m.id.clone());
    let old = serde_json::to_value(&ui.pack_slots).unwrap();
    assert!(old.get("themeOverrides").is_none());
    assert!(
        ProfileOptions::for_theme(&ui, m, global.clone())
            .unwrap()
            .0
            .is_none()
    );
    let desk = ThemeProfile::capture("Desktop".into(), &ui);
    ui.theme_profiles.push(desk.clone());
    let open = |prefs: &irori_settings_schema::settings::UiPrefs| {
        ProfileOptions::for_theme(prefs, m, global.clone())
            .unwrap()
            .0
            .unwrap()
    };
    let original = open(&ui);
    let save = |layer: &ProfileOptions, value| {
        layer.save(
            &service,
            &store,
            inventory.revision(),
            &m.id,
            &[("accent".to_string(), value)].into(),
        )
    };
    drop(ui);
    assert!(save(&original, Some(json!("bad"))).is_err());
    save(&original, Some(json!("#1234aa"))).unwrap();
    assert!(save(&original, None).is_err());
    let mut ui = store.0.lock().unwrap();
    let couch = ThemeProfile::capture("Couch".into(), &ui);
    let serialized = serde_json::to_vec(&couch).unwrap();
    let reopened: ThemeProfile = serde_json::from_slice(&serialized).unwrap();
    let restarted = PacksService::new(path);
    let accent = |slots: &PackSlotsPrefs| {
        PackComposition::saved(&restarted, slots)
            .get(PackSlotKind::Desktop)
            .unwrap()
            .manifest
            .seed
            .unwrap()
            .accent
    };
    assert_eq!(accent(&reopened.slots), "#1234aa");
    desk.restore(&mut ui);
    assert_eq!(accent(&ui.pack_slots), "#abcdef");
    assert_eq!(serde_json::to_value(&ui.pack_slots).unwrap(), old);
    reopened.restore(&mut ui);
    let local = open(&ui);
    drop(ui);
    assert_eq!(service.load_options(m).unwrap(), global);
    save(&local, None).unwrap();
    let prefs = store.0.lock().unwrap();
    assert_eq!(prefs.pack_slots, desk.slots);
    assert_eq!(accent(&prefs.pack_slots), "#abcdef");
    assert_eq!(accent(&reopened.slots), "#1234aa");
}

#[test]
fn resolved_options_returns_defaults_saved_choices_and_profile_overrides() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("packs/community.aurora");
    fs::create_dir_all(&dir).unwrap();
    let bytes = serde_json::to_vec(&sample()).unwrap();
    fs::write(dir.join("manifest.json"), &bytes).unwrap();
    let service = PacksService::new(root.path().join("packs"));
    let manifest = service.inventory().entries()[0].manifest.clone();

    // Pure in-memory defaults without disk I/O.
    let defaults = PacksService::default_options(&manifest).expect("aurora declares options");
    assert_eq!(defaults.get("accent"), Some(&json!("#7fe8dc")));
    assert_eq!(defaults.get("art"), Some(&json!(false)));

    // Saved global choices take effect via PacksService and PackComposition.
    service
        .change_option(&manifest, "art", Some(json!(true)))
        .unwrap();
    service
        .change_option(&manifest, "size", Some(json!("compact")))
        .unwrap();
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.aurora".into()),
        ..Default::default()
    };
    let view = PackComposition::saved(&service, &slots);
    let desktop = view.get(PackSlotKind::Desktop).unwrap();
    let resolved = view.resolved_options_for(&desktop).unwrap();
    assert_eq!(resolved.get("art"), Some(&json!(true)));
    assert_eq!(resolved.get("size"), Some(&json!("compact")));
    assert_eq!(resolved.get("accent"), Some(&json!("#7fe8dc")));

    // Profile theme_overrides overlay global saved choices.
    let schema = manifest.options.as_ref().unwrap();
    let accent_field = schema.fields.iter().find(|f| f.id == "accent").unwrap();
    let mut local_sel = Selection::default();
    local_sel.set(accent_field, Some(json!("#112233"))).unwrap();
    Arc::make_mut(&mut slots.theme_overrides)
        .entry("community.aurora".into())
        .or_default()
        .insert(schema.version, serde_json::to_value(&local_sel).unwrap());
    let mut bp_manifest = manifest.clone();
    let bp_opts = service
        .apply_and_resolve_options(&mut bp_manifest, &slots)
        .unwrap();
    assert_eq!(bp_opts.get("accent"), Some(&json!("#112233")));
    assert_eq!(bp_opts.get("art"), Some(&json!(true)));
    assert_eq!(bp_manifest.seed.as_ref().unwrap().accent, "#112233");

    // Manifest without options returns None.
    let mut plain = manifest;
    plain.options = None;
    assert!(PacksService::default_options(&plain).is_none());
    assert!(service.resolved_options(&plain, &slots).is_none());
}

#[test]
fn mixed_desktop_parts_preserve_v2_scenes_and_resolve_layout_pack_options() {
    let root = tempfile::tempdir().unwrap();
    let packs_root = root.path().join("packs");
    let base_dir = packs_root.join("community.base-palette");
    let layout_dir = packs_root.join("community.layout-v2");
    fs::create_dir_all(&base_dir).unwrap();
    fs::create_dir_all(&layout_dir).unwrap();

    fs::write(
        base_dir.join("manifest.json"),
        serde_json::to_vec(&json!({
            "manifest_version": 2,
            "id": "community.base-palette",
            "name": "Base Palette",
            "version": "1.0.0",
            "targets": ["desktop"],
            "seed": {
                "background": "#101218",
                "surface": "#181c26",
                "foreground": "#f1f3f5",
                "accent": "#ff6b2c"
            },
            "options": {
                "version": 1,
                "fields": [
                    {
                        "id": "accent",
                        "label": "Accent",
                        "target": "seed.accent",
                        "control": { "type": "color", "default": "#ff6b2c" }
                    }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    fs::write(
        layout_dir.join("manifest.json"),
        serde_json::to_vec(&json!({
            "manifest_version": 2,
            "id": "community.layout-v2",
            "name": "Layout V2",
            "version": "1.0.0",
            "targets": ["desktop"],
            "options": {
                "version": 1,
                "fields": [
                    {
                        "id": "density_mode",
                        "label": "Density",
                        "target": "desktop.card.density",
                        "control": {
                            "type": "select",
                            "default": "comfortable",
                            "choices": [
                                { "value": "compact", "label": "Compact" },
                                { "value": "comfortable", "label": "Comfortable" }
                            ]
                        }
                    }
                ]
            },
            "scenes": {
                "desktop.library": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "root",
                            "kind": "column",
                            "children": [
                                {
                                    "id": "compact-only",
                                    "kind": "title",
                                    "when": "options.density_mode == 'compact'"
                                }
                            ]
                        }
                    }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let service = PacksService::new(packs_root);
    let layout_manifest = service
        .get_installed("community.layout-v2")
        .unwrap()
        .manifest;
    service
        .change_option(&layout_manifest, "density_mode", Some(json!("compact")))
        .unwrap();

    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.base-palette".into()),
        ..Default::default()
    };
    PackSlotKind::Structure.set(&mut slots, Some("community.layout-v2".into()));

    let view = PackComposition::saved(&service, &slots);
    let desktop = view.get(PackSlotKind::Desktop).unwrap();
    let mut issues = Vec::new();
    let compiled = desktop.compiled(&mut issues);
    assert!(issues.is_empty(), "unexpected scene issues: {issues:?}");
    assert!(
        compiled
            .0
            .get("desktop.library")
            .and_then(|s| s.v2.as_ref())
            .is_some(),
        "mixed Desktop parts must preserve composition.version: 2 scenes from pinned Structure pack"
    );

    let mut choices = irori_settings_schema::settings::SceneChoices::default();
    choices.update("desktop.library", |c| c.layout = true);
    let compared = desktop.comparison_scenes(crate::PackTarget::Desktop, &choices);
    assert!(
        compared
            .get("desktop.library")
            .and_then(|s| s.composition_v2.as_ref())
            .is_some(),
        "comparison_scenes must preserve composition_v2 scenes"
    );

    let resolved = view.resolved_options_for(&desktop).unwrap();
    assert_eq!(resolved.get("density_mode"), Some(&json!("compact")));
    assert!(resolved.get("accent").is_none());

    // Pinning Structure to Builtin disables pack layout options instead of leaking base options.
    PackSlotKind::Structure.set(&mut slots, Some(PackSlotsPrefs::BUILTIN.into()));
    let builtin_view = PackComposition::saved(&service, &slots);
    let builtin_desktop = builtin_view.get(PackSlotKind::Desktop).unwrap();
    assert!(
        builtin_view
            .resolved_options_for(&builtin_desktop)
            .is_none()
    );
}
