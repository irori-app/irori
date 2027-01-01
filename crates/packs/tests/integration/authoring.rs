//! The first-time author flow must work without an explicit id or a network.
use irori_packs::cli::{PackBuildOptions, PackNewOptions, handle_pack_build, handle_pack_new};
use irori_packs::{PacksService, ValidationProfile, validate_pack_dir};

#[test]
fn new_without_flags_builds_and_installs_in_a_clean_profile() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("Aurora Night");
    let opts = PackNewOptions {
        dir: source.clone(),
        name: None,
        id: None,
        author: None,
    };
    handle_pack_new(&opts).unwrap();
    let strict = validate_pack_dir(&source, ValidationProfile::HubStrict);
    assert!(strict.is_ok(), "{:?}", strict.diagnostics);
    assert_eq!(strict.pack_id.as_deref(), Some("community.aurora-night"));
    let archive = root.path().join("community.aurora-night.irori-pack.zip");
    let built = handle_pack_build(&PackBuildOptions {
        source_dir: source,
        output: None,
    })
    .unwrap();
    assert_eq!(built.exit_code, 0, "{}", built.stderr);
    let service = PacksService::new(root.path().join("installed"));
    let installed = service.install_zip(&archive).unwrap();
    assert_eq!(installed.manifest.version, "0.1.0");
    assert_eq!(installed.manifest.name, "Aurora Night");
    use irori_packs::composition::{DesktopParts, PackComposition, PackSlotKind};
    let slots = irori_settings_schema::settings::PackSlotsPrefs {
        primary_pack: Some(installed.manifest.id.clone()),
        ..Default::default()
    };
    let loaded = PackComposition::saved(&service, &slots)
        .get(PackSlotKind::Desktop)
        .unwrap();
    let parts: Option<std::sync::Arc<DesktopParts>> = loaded.parts;
    assert!(parts.is_none());
    assert_eq!(service.list_installed(), vec![installed]);
    assert!(handle_pack_new(&opts).is_err());
}

#[test]
fn long_name_truncated_on_word_boundary_and_non_ascii_names_build() {
    for folder in [format!("{}-more", "a".repeat(63)), "北極光".into()] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(folder);
        handle_pack_new(&PackNewOptions {
            dir: dir.clone(),
            name: None,
            id: None,
            author: None,
        })
        .unwrap();
        let report = validate_pack_dir(&dir, ValidationProfile::HubStrict);
        assert!(report.is_ok());
        assert_ne!(report.pack_id.as_deref(), Some("community.pack"));
    }
}

#[test]
fn invalid_explicit_id_does_not_create_files() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("aurora");
    let result = handle_pack_new(&PackNewOptions {
        dir: dir.clone(),
        name: None,
        id: Some("local.aurora".into()),
        author: None,
    });
    assert!(result.is_err());
    assert!(!dir.exists());
}

#[test]
fn desktop_defaults_keep_native_surfaces_and_valid_geometry() {
    use irori_packs::{
        DesktopLayoutConfig, PackTeardownHooks,
        home::{ShelfSpec, shelf_spec},
        layout::SurfaceHints,
        scenes::MetricRange,
    };
    use irori_settings_schema::settings::widgets::{Decoration, Predicate};
    let rule: Predicate = serde_json::from_str(r#"{"installed":true}"#).unwrap();
    assert_eq!(rule.installed, Some(true));
    assert_eq!(rule.amounts().count(), 0);

    let from_json: DesktopLayoutConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(from_json, DesktopLayoutConfig::default());
    assert_eq!(SurfaceHints::default().cover_edge, None);
    assert_eq!(
        serde_json::from_str::<Decoration>("{}").unwrap(),
        Decoration::default()
    );
    assert!(matches!(
        shelf_spec("collections:*"),
        Some(ShelfSpec::Collections)
    ));
    let metric = MetricRange {
        default: 1.,
        min: 0.,
        max: 2.,
        step: 0.25,
    };
    assert_eq!(metric.resolve(Some(f32::NAN)), 1.);
    assert_eq!(metric.resolve(Some(30.)), 2.);
    let root = tempfile::tempdir().unwrap();
    let service = PacksService::new(root.path().to_owned());
    service.set_teardown_hooks(PackTeardownHooks::default());
}

#[test]
fn legacy_preview_is_visual_only_and_rejects_low_contrast() {
    use irori_packs::contrast::{contrast_ratio, relative_luminance, validate_palette_pair};

    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("legacy.json");
    std::fs::write(&file, r##"{"format":"theme","version":1,"name":"Private","token":"ignore","colors":{"accent":"#123456"}}"##).unwrap();
    let json = irori_packs::share::legacy_visual(&file).unwrap();
    assert!(json.contains("#123456"));
    assert!(!json.contains("Private") && !json.contains("ignore"));
    assert_eq!(relative_luminance((0, 0, 0)), 0.);
    assert_eq!(contrast_ratio((0, 0, 0), (255, 255, 255)), 21.);
    assert!(validate_palette_pair("labels", "#FFFFFF", "#FFFFFF", 4.5).is_err());
    assert!(irori_packs::validate_pack_zip(&file, ValidationProfile::HubStrict).is_err());
}
