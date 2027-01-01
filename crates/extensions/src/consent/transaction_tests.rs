use super::super::tests::write_ext_dir;
use super::*;

const ID: &str = "community.recovery";

fn fixture() -> (tempfile::TempDir, ConsentStore, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConsentStore::new(ExtensionStorageLayout::under(tmp.path()));
    let src = tmp.path().join("src");
    write_ext_dir(&src, ID, "1.0.0", &Default::default(), "v1");
    let (active, _) = store.install_with_consent(&src).unwrap();
    (tmp, store, active)
}

#[test]
fn recovery_is_idempotent_before_between_and_after_both_renames_and_grant_commit() {
    for step in 0..=5 {
        let (_tmp, store, active) = fixture();
        let dir = journal(store.layout(), ID);
        let stage = dir.join("next");
        let manifest = write_ext_dir(&stage, ID, "2.0.0", &Default::default(), "v2");
        let next = store.next_grant(&manifest, sha256_hex(b"v2")).unwrap();
        if step >= 1 {
            json_store::write(
                &dir.join("intent.json"),
                &Intent {
                    next: next.clone(),
                    pending: false,
                    replace: true,
                },
            )
            .unwrap();
        }
        if step >= 2 {
            fs::rename(&active, dir.join("previous")).unwrap();
        }
        if step >= 3 {
            fs::rename(&stage, &active).unwrap();
        }
        if step == 4 {
            json_store::write(&store.layout().grants_path(ID), &next).unwrap();
        }
        if step == 5 {
            fs::write(active.join("index.js"), "foreign").unwrap();
        }
        store.recover_changes();
        store.recover_changes();
        if step == 5 {
            assert!(store.verify_installed_before_spawn(ID).is_err());
            assert_eq!(
                fs::read_to_string(active.join("index.js")).unwrap(),
                "foreign"
            );
            assert!(dir.join("previous").is_dir());
        } else {
            let (manifest, body, grant) = store.verify_installed_before_spawn(ID).unwrap();
            assert_eq!(body, if step == 4 { "v2" } else { "v1" }, "step {step}");
            assert_eq!(manifest.version, grant.version);
            assert!(!dir.exists());
        }
    }
}

#[test]
fn an_outdated_dialog_cannot_accept_or_discard_a_replacement() {
    let (tmp, store, _) = fixture();
    let src = tmp.path().join("update");
    let perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };
    write_ext_dir(&src, ID, "2.0.0", &perms, "v2");
    store.stage_upgrade(&src).unwrap();
    let stale = store.pending_upgrade_report(ID).unwrap().unwrap();
    write_ext_dir(&src, ID, "2.0.0", &perms, "replaced");
    store.stage_upgrade(&src).unwrap();
    for approve in [true, false] {
        assert!(store.resolve_reviewed_pending(&stale, approve).is_err());
        assert_eq!(store.verify_installed_before_spawn(ID).unwrap().1, "v1");
    }
    let current = store.pending_upgrade_report(ID).unwrap().unwrap();
    store.resolve_reviewed_pending(&current, true).unwrap();
    assert_eq!(
        store.verify_installed_before_spawn(ID).unwrap().1,
        "replaced"
    );
    assert!(store.pending_upgrade_report(ID).unwrap().is_none());
}

#[test]
fn two_reviews_of_the_same_base_cannot_both_commit() {
    let (tmp, store, _) = fixture();
    let old = store.read_grant(ID).unwrap().unwrap();
    let update = |body: &str| {
        let path = tmp.path().join(body);
        let m = write_ext_dir(&path, ID, "2.0.0", &Default::default(), body);
        let review = ExtensionConsentReport::build(&m, sha256_hex(body.as_bytes()), Some(&old));
        store.install_reviewed(&path, &review).is_ok()
    };
    std::thread::scope(|s| {
        let a = s.spawn(|| update("A"));
        let b = s.spawn(|| update("B"));
        assert_ne!(a.join().unwrap(), b.join().unwrap());
    });
    assert!(matches!(
        store.verify_installed_before_spawn(ID).unwrap().1.as_str(),
        "A" | "B"
    ));
}

#[test]
fn over_budget_ancillary_file_keeps_the_last_version() {
    let (tmp, store, _) = fixture();
    let src = tmp.path().join("update");
    write_ext_dir(&src, ID, "2.0.0", &Default::default(), "v2");
    File::create(src.join("auxiliary"))
        .unwrap()
        .set_len(MAX_EXT_ARCHIVE_UNPACKED_BYTES + 1)
        .unwrap();
    assert!(store.stage_upgrade(&src).is_err());
    assert_eq!(store.verify_installed_before_spawn(ID).unwrap().1, "v1");
    assert!(!journal(store.layout(), ID).exists());
}

#[cfg(unix)]
#[test]
fn staging_and_recovery_reject_symlinks() {
    use std::os::unix::fs::symlink;
    let (tmp, store, active) = fixture();
    let src = tmp.path().join("update");
    write_ext_dir(&src, ID, "2.0.0", &Default::default(), "v2");
    symlink(&active, src.join("link")).unwrap();
    assert!(store.stage_upgrade(&src).is_err());
    fs::remove_file(src.join("link")).unwrap();
    symlink(
        tmp.path(),
        store.layout().extensions_data_dir().join(".pending"),
    )
    .unwrap();
    assert!(store.stage_upgrade(&src).is_err());
    assert_eq!(store.verify_installed_before_spawn(ID).unwrap().1, "v1");
}

#[test]
fn interrupted_upgrade_never_reactivates_a_revoked_predecessor() {
    let (tmp, store, active) = fixture();
    store.block_catalog_version(ID, "1.0.0").unwrap();
    let dir = journal(store.layout(), ID);
    let stage = dir.join("next");
    let manifest = write_ext_dir(&stage, ID, "2.0.0", &Default::default(), "v2");
    let next = store.next_grant(&manifest, sha256_hex(b"v2")).unwrap();
    json_store::write(
        &dir.join("intent.json"),
        &Intent {
            next,
            pending: false,
            replace: true,
        },
    )
    .unwrap();
    fs::rename(&active, dir.join("previous")).unwrap();
    fs::rename(&stage, &active).unwrap();
    drop(store);
    let store = ConsentStore::new(ExtensionStorageLayout::under(tmp.path()));
    store.recover_changes();
    assert!(!dir.exists());
    assert_eq!(store.read_grant(ID).unwrap().unwrap().version, "1.0.0");
    assert!(store.verify_installed_before_spawn(ID).is_err());
}
