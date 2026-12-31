use super::super::tests::write_ext_dir;
use super::*;
use crate::{dx::projects::package_example, inventory::inspect_catalog_archive};
use std::fs;

const ID: &str = "community.catalog";
const HOST: &str = "https://api.example.org";

fn archive(version: &str, script: &str, secrets: bool) -> Vec<u8> {
    let tmp = tempfile::tempdir().unwrap();
    let permissions = ExtensionPermissions {
        hosts: vec![HOST.to_owned()],
        secrets,
        ..Default::default()
    };
    let manifest = write_ext_dir(
        &tmp.path().join("fixture"),
        ID,
        version,
        &permissions,
        script,
    );
    let zip = package_example(
        tmp.path(),
        &serde_json::to_string(&manifest).unwrap(),
        script,
    )
    .unwrap();
    fs::read(zip).unwrap()
}

fn install(store: &ConsentStore, bytes: &[u8]) -> Result<ExtensionGrant> {
    let (candidate, _dir) = inspect_catalog_archive(bytes, store)?;
    store.install_reviewed_from_catalog(
        &candidate.staging_dir,
        &candidate.report,
        &sha256_hex(bytes),
    )
}

fn store(tmp: &tempfile::TempDir) -> ConsentStore {
    ConsentStore::new(ExtensionStorageLayout::under(tmp.path()))
}

#[test]
fn only_the_reviewed_archive_manifest_and_code_can_commit_or_execute() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(&tmp);
    let bytes = archive("1.0.0", "/* v1 */", false);
    let (candidate, _dir) = inspect_catalog_archive(&bytes, &db).unwrap();
    let hash = sha256_hex(&bytes);
    let approve = |sha: &str| {
        db.install_reviewed_from_catalog(&candidate.staging_dir, &candidate.report, sha)
    };
    assert!(approve(&sha256_hex(b"another ZIP")).is_err());
    assert!(approve("").is_err());
    assert!(
        db.install_reviewed(&candidate.staging_dir, &candidate.report)
            .is_err()
    );
    let (mut manifest, _) = load_extension_dir(&candidate.staging_dir).unwrap();
    manifest.permissions.secrets = true;
    json_store::write(&candidate.staging_dir.join("extension.json"), &manifest).unwrap();
    assert!(approve(&hash).is_err());
    assert!(db.read_grant(ID).unwrap().is_none());
    assert!(!db.layout().bundle_dir(ID).exists());

    let grant = install(&db, &bytes).unwrap();
    assert_eq!(grant.catalog_zip_sha256.as_ref(), Some(&hash));
    assert_eq!(grant.bundle_sha256, sha256_hex(b"/* v1 */"));
    let (mut manifest, body, _) = db.verify_installed_before_spawn(ID).unwrap();
    assert!(
        db.verify_bundle_before_spawn(&manifest, b"new code")
            .is_err()
    );
    manifest.name.push_str(" changed");
    assert!(
        db.verify_bundle_before_spawn(&manifest, body.as_bytes())
            .is_err()
    );
    let mut broken = grant;
    broken.catalog_manifest_sha256 = None;
    json_store::write(&db.layout().grants_path(ID), &broken).unwrap();
    assert!(db.verify_installed_before_spawn(ID).is_err());
}

#[test]
fn a_local_grant_remains_readable_and_denied_hosts_survive_a_reviewed_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(&tmp);
    let src = tmp.path().join("local");
    let permissions = ExtensionPermissions {
        hosts: vec![HOST.to_string()],
        ..Default::default()
    };
    write_ext_dir(&src, ID, "1.0.0", &permissions, "local");
    let (_, original) = db.install_with_consent(&src).unwrap();
    let raw = fs::read_to_string(db.layout().grants_path(ID)).unwrap();
    assert!(!raw.contains("catalog_"));
    assert_eq!(db.read_grant(ID).unwrap(), Some(original));
    let bytes = archive("1.0.1", "/* v2 */", true);
    let (candidate, _dir) = inspect_catalog_archive(&bytes, &db).unwrap();
    assert!(candidate.report.requires_consent);
    assert!(
        candidate
            .report
            .diff
            .as_ref()
            .unwrap()
            .added_flags
            .contains(&"secrets".to_string())
    );
    // Closing review changes neither the running grant nor the existing files.
    assert_eq!(db.verify_installed_before_spawn(ID).unwrap().1, "local");
    db.revoke_host(ID, HOST).unwrap();
    assert!(
        db.install_reviewed_from_catalog(
            &candidate.staging_dir,
            &candidate.report,
            &sha256_hex(&bytes)
        )
        .is_err()
    );
    assert_eq!(db.verify_installed_before_spawn(ID).unwrap().1, "local");
    let next = install(&db, &bytes).unwrap();
    assert!(next.granted_permissions.secrets);
    assert!(next.effective_hosts().is_empty());
    assert_eq!(
        store(&tmp).verify_installed_before_spawn(ID).unwrap().2,
        next
    );
}

#[test]
fn simultaneous_catalog_reviews_publish_exactly_one_grant_and_matching_files() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(&tmp);
    let a = archive("1.0.1", "/* option a */", false);
    let b = archive("1.0.2", "/* option b */", true);
    let barrier = std::sync::Barrier::new(2);
    let commit = |bytes: &[u8]| {
        let (candidate, _dir) = inspect_catalog_archive(bytes, &db).unwrap();
        barrier.wait();
        db.install_reviewed_from_catalog(
            &candidate.staging_dir,
            &candidate.report,
            &sha256_hex(bytes),
        )
        .is_ok()
    };
    let a_won = std::thread::scope(|s| {
        let first = s.spawn(|| commit(&a));
        let second = s.spawn(|| commit(&b));
        let won = first.join().unwrap();
        assert_ne!(won, second.join().unwrap());
        won
    });
    let (_, body, grant) = db.verify_installed_before_spawn(ID).unwrap();
    assert_eq!(
        body,
        if a_won {
            "/* option a */"
        } else {
            "/* option b */"
        }
    );
    assert_eq!(
        grant.catalog_zip_sha256,
        Some(sha256_hex(if a_won { &a } else { &b }))
    );
}

#[test]
fn critical_receipts_survive_restart_reinstall_and_a_failed_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(&tmp);
    let bytes = archive("1.0.0", "/* v1 */", false);
    install(&db, &bytes).unwrap();
    let (mut manifest, body, _) = db.verify_installed_before_spawn(ID).unwrap();
    assert!(db.block_catalog_version(ID, "1.0.0").unwrap());
    assert!(!db.block_catalog_version(ID, "v1.0.0+metadata").unwrap());
    drop(db);

    let db = store(&tmp);
    assert!(db.verify_installed_before_spawn(ID).is_err());
    assert!(
        db.verify_bundle_before_spawn(&manifest, body.as_bytes())
            .is_err()
    );
    manifest.version = "2.0.0".into();
    assert!(
        db.verify_bundle_before_spawn(&manifest, body.as_bytes())
            .is_err()
    );
    assert!(install(&db, &bytes).is_err());
    let next = archive("1.0.1", "/* clean */", false);
    assert!(install(&db, &next[..next.len() / 2]).is_err());
    assert!(db.verify_installed_before_spawn(ID).is_err());
    let grant = install(&db, &next).unwrap();
    assert_eq!(db.verify_installed_before_spawn(ID).unwrap().2, grant);
    assert!(db.block_catalog_version(ID, "*").unwrap());
    assert!(store(&tmp).verify_installed_before_spawn(ID).is_err());
    assert!(db.block_catalog_version("../escape", "1.0.0").is_err());
}

#[test]
fn unreadable_critical_receipts_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(&tmp);
    install(&db, &archive("1.0.0", "/* v1 */", false)).unwrap();
    fs::write(db.block_path(ID), b"[").unwrap();
    assert!(db.verify_installed_before_spawn(ID).is_err());
    assert!(db.block_catalog_version(ID, "1.0.0").is_err());
    #[cfg(unix)]
    {
        fs::remove_file(db.block_path(ID)).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("missing"), db.block_path(ID)).unwrap();
        assert!(db.verify_installed_before_spawn(ID).is_err());
    }
}
