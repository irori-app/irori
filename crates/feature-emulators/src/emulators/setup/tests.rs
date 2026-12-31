use irori_settings_schema::AppSettings;
use irori_ui::store_ports::emulation::FolderScanSummary;

use super::*;

#[test]
fn found_paths_deduplicates_detected_folders() {
    let plan = RomPlan {
        add: vec![
            ("n64".into(), PathBuf::from("/roms/n64")),
            ("n64".into(), PathBuf::from("/roms/n64")),
            ("ps2".into(), PathBuf::from("/roms/ps2")),
        ],
        already: 0,
        unplayable: Vec::new(),
    };
    assert_eq!(
        found_paths(&plan),
        vec![PathBuf::from("/roms/n64"), PathBuf::from("/roms/ps2")]
    );
    let mut excluded = HashSet::new();
    excluded.insert(PathBuf::from("/roms/n64"));
    assert_eq!(
        selected_paths_excluding(&plan, &excluded),
        vec![PathBuf::from("/roms/ps2")]
    );
}

#[test]
fn collect_folder_rows_includes_auto_detected_roots_and_unrecognized_subfolders() {
    crate::i18n::register();
    let mut rom_folder_systems = BTreeMap::new();
    rom_folder_systems.insert("/roms/CHD/Custom".to_string(), "saturn".to_string());
    let app = AppSettings {
        rom_folders: vec![
            "/roms/Sony Playstation 2".to_string(),
            "/roms/CHD".to_string(),
        ],
        rom_folder_systems,
        ..Default::default()
    };

    let report = vec![
        FolderScanSummary {
            path: PathBuf::from("/roms/Sony Playstation 2"),
            root: PathBuf::from("/roms/Sony Playstation 2"),
            resolved_system: Some("ps2".into()),
            overridden: false,
            games: 12,
            unrecognized_no_folder_system: 0,
            unrecognized_ambiguous: 0,
        },
        FolderScanSummary {
            path: PathBuf::from("/roms/CHD"),
            root: PathBuf::from("/roms/CHD"),
            resolved_system: None,
            overridden: false,
            games: 5,
            unrecognized_no_folder_system: 0,
            unrecognized_ambiguous: 0,
        },
        FolderScanSummary {
            path: PathBuf::from("/roms/CHD/Mystery"),
            root: PathBuf::from("/roms/CHD"),
            resolved_system: None,
            overridden: false,
            games: 0,
            unrecognized_no_folder_system: 2,
            unrecognized_ambiguous: 1,
        },
        FolderScanSummary {
            path: PathBuf::from("/roms/CHD/Custom"),
            root: PathBuf::from("/roms/CHD"),
            resolved_system: Some("saturn".into()),
            overridden: true,
            games: 4,
            unrecognized_no_folder_system: 0,
            unrecognized_ambiguous: 0,
        },
    ];

    let rows = folders::collect_folder_rows(&app, &report);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].auto_system.map(|s| s.id.as_str()), Some("ps2"));
    assert!(!rows[0].is_subfolder);
    assert_eq!(rows[1].display_path, "/roms/CHD");
    assert!(!rows[1].is_subfolder);
    assert!(rows[2].is_subfolder);
    assert_eq!(rows[2].display_path, "Mystery");
    assert_eq!(rows[2].unrecognized_total(), 3);
    assert!(folders::unrecognized_summary(2, 1).is_some());
    assert!(rows[3].is_subfolder);
    assert_eq!(rows[3].override_system.as_deref(), Some("saturn"));

    let choices = folders::system_choices(rows[0].auto_system);
    assert_eq!(choices[0].value.as_ref(), "");
    assert!(choices[0].title.contains("PlayStation 2"));
}
