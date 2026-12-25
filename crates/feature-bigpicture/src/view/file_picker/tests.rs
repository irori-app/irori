use super::*;

#[tokio::test]
async fn list_subdirs_skips_hidden_and_files_and_sorts() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("Zeta")).unwrap();
    std::fs::create_dir(dir.path().join("alpha")).unwrap();
    std::fs::create_dir(dir.path().join(".hidden")).unwrap();
    std::fs::write(dir.path().join("file.txt"), "hi").unwrap();
    let names: Vec<String> = list_subdirs(dir.path())
        .await
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(names, vec!["alpha", "Zeta"]);
}

#[tokio::test]
async fn list_dir_entries_filters_files_by_extension() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("Backups")).unwrap();
    std::fs::write(dir.path().join("game.json"), "{}").unwrap();
    std::fs::write(dir.path().join("prefix.tar.zst"), "zst").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "hi").unwrap();
    let (dirs, json_files) = list_dir_entries(dir.path(), Some(&[".json"]))
        .await
        .expect("read temp dir");
    assert_eq!(dirs.len(), 1);
    assert_eq!(
        json_files.into_iter().map(|(n, _)| n).collect::<Vec<_>>(),
        vec!["game.json"]
    );
    let (_, zst_files) = list_dir_entries(dir.path(), Some(&[".tar.zst"]))
        .await
        .expect("read temp dir");
    assert_eq!(
        zst_files.into_iter().map(|(n, _)| n).collect::<Vec<_>>(),
        vec!["prefix.tar.zst"]
    );
}

#[test]
fn save_file_mode_normalizes_extension_and_exposes_edit_row() {
    let state = FilePickerState {
        title: "Save".into(),
        target: FilePickerTarget::InstallDir,
        mode: FilePickerMode::SaveFile {
            filename: "my-backup".into(),
            extension: ".tar.zst",
        },
        current: PathBuf::from("/tmp"),
        drives: Vec::new(),
        subdirs: Vec::new(),
        files: Vec::new(),
        error: None,
        osk: None,
        scroll: ScrollHandle::new(),
        audio_count: 0,
        has_current: false,
        loading: false,
        ix: 0,
        _task: None,
    };
    assert_eq!(
        state.normalized_save_filename().as_deref(),
        Some("my-backup.tar.zst")
    );
    let rows = state.rows();
    assert_eq!(rows.first(), Some(&PickerRow::SelectCurrent));
    assert_eq!(rows.get(1), Some(&PickerRow::EditFilename));
}

#[test]
fn save_file_strips_existing_extension_and_rejects_hidden_dotfiles() {
    assert_eq!(strip_save_extension("hades.tar.zst", ".tar.zst"), "hades");
    assert_eq!(strip_save_extension("hades.TAR.ZST", ".tar.zst"), "hades");
    assert_eq!(strip_save_extension("hades", ".tar.zst"), "hades");

    let make = |name: &str| FilePickerState {
        title: "Save".into(),
        target: FilePickerTarget::InstallDir,
        mode: FilePickerMode::SaveFile {
            filename: name.into(),
            extension: ".tar.zst",
        },
        current: PathBuf::from("/tmp"),
        drives: Vec::new(),
        subdirs: Vec::new(),
        files: Vec::new(),
        error: None,
        osk: None,
        scroll: ScrollHandle::new(),
        audio_count: 0,
        has_current: false,
        loading: false,
        ix: 0,
        _task: None,
    };
    assert_eq!(
        make("...").normalized_save_filename().as_deref(),
        Some("backup.tar.zst"),
        "dot-only names must fall back to a visible filename instead of a hidden .tar.zst"
    );
    assert_eq!(
        make(".tar.zst").normalized_save_filename().as_deref(),
        Some("backup.tar.zst"),
        "extension-only names must fall back to a visible filename instead of a hidden .tar.zst"
    );
    assert_eq!(
        make("hades.tar.zst").normalized_save_filename().as_deref(),
        Some("hades.tar.zst")
    );
}
