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
