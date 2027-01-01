use std::{fs, io::Write as _, path::Path};

use irori_packs::{
    MAX_PACK_UNPACKED_BYTES, PacksService, build_pack_archive,
    local::{LocalReview, review_local_source},
};

fn archive(out: &Path, names: &[&str]) -> anyhow::Result<()> {
    let mut zip = zip::ZipWriter::new(fs::File::create(out)?);
    for name in names {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"{}")?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn rejects_missing_conflicting_nested_linked_and_oversized_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("source");
    fs::create_dir(&dir).unwrap();
    assert!(review_local_source(&dir).is_err());
    for file in ["manifest.json", "extension.json"] {
        fs::write(dir.join(file), "{}").unwrap();
    }
    assert!(
        review_local_source(&dir)
            .unwrap_err()
            .to_string()
            .contains("conflicting")
    );
    assert!(review_local_source(&dir.join("manifest.json")).is_err());
    let file = tmp.path().join("wrong.irori-ext.zip");
    archive(&file, &["manifest.json", "extension.json"]).unwrap();
    assert!(
        review_local_source(&file)
            .unwrap_err()
            .to_string()
            .contains("conflicting")
    );
    archive(&file, &["subfolder/extension.json"]).unwrap();
    assert!(review_local_source(&file).is_err());
    archive(&file, &["extension.json"]).unwrap();
    assert!(matches!(
        review_local_source(&file).unwrap(),
        LocalReview::Extension(_)
    ));
    fs::remove_file(dir.join("manifest.json")).unwrap();
    assert!(
        matches!(review_local_source(&dir.join("extension.json")).unwrap(), LocalReview::Extension(p) if p == dir)
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, dir.join("manifest.json")).unwrap();
        assert!(review_local_source(&dir).is_err());
        assert!(review_local_source(&dir.join("manifest.json")).is_err());
    }
    fs::File::create(&file)
        .unwrap()
        .set_len(MAX_PACK_UNPACKED_BYTES + 1)
        .unwrap();
    assert!(review_local_source(&file).is_err());
    fs::write(&file, r#"{"format":"other","name":"wrong","version":1}"#).unwrap();
    assert!(review_local_source(&file).is_err());
}

#[test]
fn folder_and_renamed_zip_install_identical_reviewed_bytes_in_clean_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("aurora");
    let zip = tmp.path().join("aurora.irori-ext.zip");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("manifest.json"), r##"{
        "manifest_version":2, "name":"Aurora","id":"studio.aurora","version":"0.1.0",
        "seed":{"background":"#111722","surface":"#202A36","foreground":"#EBF6FA","accent":"#73E3BF"}
    }"##).unwrap();
    build_pack_archive(&dir, &zip).unwrap();
    let LocalReview::Pack(folder) = review_local_source(&dir.join("manifest.json")).unwrap() else {
        panic!()
    };
    let LocalReview::Pack(zipped) = review_local_source(&zip).unwrap() else {
        panic!()
    };
    fs::write(&zip, "replaced").unwrap();
    assert!(!zipped.converted());
    assert_eq!(folder.manifest(), zipped.manifest());
    let svc = PacksService::new(tmp.path().join("one"));
    let a = folder.install(&svc).unwrap();
    let b = zipped
        .install(&PacksService::new(tmp.path().join("two")))
        .unwrap();
    assert_eq!(a.manifest, b.manifest);
    fs::write(a.dir.join("keep"), "existing").unwrap();
    assert!(zipped.install(&svc).is_err());
    assert_eq!(fs::read_to_string(a.dir.join("keep")).unwrap(), "existing");
    assert_eq!(fs::read_dir(svc.packs_root()).unwrap().count(), 1);
}

#[test]
fn legacy_conversion_is_a_reviewable_copy_and_cancel_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("theme.data");
    let src = r##"{"format":"irori-bigpicture-theme","version":1,"name":"Céu","colors":{"accent":"#73E3BF"}}"##;
    fs::write(&file, src).unwrap();
    let svc = PacksService::new(tmp.path().join("packs"));
    drop(review_local_source(&file).unwrap());
    assert!(!svc.packs_root().exists());
    let LocalReview::Pack(copy) = review_local_source(&file).unwrap() else {
        panic!()
    };
    assert!(copy.converted());
    assert_eq!(copy.manifest().manifest_version, 2);
    assert_eq!(copy.manifest().name, "Céu");
    let installed = copy.install(&svc).unwrap();
    assert_eq!(installed.manifest, *copy.manifest());
    assert_eq!(fs::read_to_string(file).unwrap(), src);
}
