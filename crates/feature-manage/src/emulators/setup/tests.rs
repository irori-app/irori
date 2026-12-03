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
}
