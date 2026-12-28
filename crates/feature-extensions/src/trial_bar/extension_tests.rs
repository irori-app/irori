use super::*;
use irori_extensions::{ExtensionStorageLayout, extract_extension_zip};
use irori_packs::{
    CatalogEnvelope, CatalogPayload, Ed25519SigningKey, RevocationEntry, RevocationSeverity,
    RevokedVersions, TrustedKey,
};
use std::io::{Cursor, Write as _};

const NOW: i64 = 1_800_000_000;
const ID: &str = "community.example";

fn archive(id: &str, version: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let manifest = serde_json::json!({"manifest_version":1,"id":id,"version":version,
        "name":"Example","entry":"index.js","api_version":"1","permissions":{"library_read":true}});
    zip.start_file("extension.json", options).unwrap();
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    zip.start_file("index.js", options).unwrap();
    zip.write_all(b"throw new Error('review must never execute the bundle');")
        .unwrap();
    zip.finish().unwrap().into_inner()
}

fn signed(bytes: &[u8], state: &Path) -> (TrialApproval, ConsentStore, Ed25519SigningKey) {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let root = RootPayload {
        version: 1,
        issued_at: NOW - 100,
        expires_at: NOW + 10_000_000,
        threshold: 1,
        root_keys: vec![TrustedKey::from_public_key(
            "root",
            &root_key.public_key(),
            NOW - 200,
            NOW + 15_000_000,
        )],
        catalog_keys: vec![TrustedKey::from_public_key(
            "feed",
            &key.public_key(),
            NOW - 200,
            NOW + 12_000_000,
        )],
    };
    let (hash, sig) = key.sign_package_bytes(bytes);
    let entry: CatalogPackEntry = serde_json::from_value(serde_json::json!({
        "id":ID,"version":"1.1.0","name":"Example","kind":"extension",
        "download_url":"https://example.org/extension.zip","size_bytes":bytes.len(),
        "sha256":hash,"package_signature":sig.to_base64()
    }))
    .unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: NOW - 60,
        expires_at: NOW + 3600,
        key_id: "feed".into(),
        revoked: vec![],
        packs: vec![entry.clone()],
    };
    let mut trust = open_trust_store(state, Some(root.clone())).unwrap();
    let catalog = trust
        .verify_and_record_catalog(&CatalogEnvelope::sign(&payload, &key).unwrap(), NOW)
        .unwrap();
    let store = ConsentStore::new(ExtensionStorageLayout::under(state));
    (
        TrialApproval {
            catalog: Arc::new(catalog),
            entry,
            root: Some(root),
        },
        store,
        key,
    )
}

#[test]
fn static_review_and_cancel_are_inert_and_consent_reopens_the_same_package() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path();
    let bytes = archive(ID, "1.1.0");
    let (proof, store, _) = signed(&bytes, state);
    for accept in [false, true] {
        let review = Review::prepare(proof.clone(), bytes.clone(), &store, state, NOW).unwrap();
        assert!(review.report.permissions.library_read);
        assert!(store.read_grant(ID).unwrap().is_none());
        assert!(!store.layout().extensions_data_dir().join(ID).exists());
        if accept {
            let checked = review.reopen(&store, state, NOW + 1).unwrap();
            let path = checked.candidate.staging_dir.clone();
            let (_, grant) = store.install_with_consent(&path).unwrap();
            assert_eq!(grant.bundle_sha256, checked.candidate.report.bundle_sha256);
            drop(checked);
            assert!(!path.exists());
        }
    }
    assert!(Review::prepare(proof, bytes, &store, state, NOW + 2).is_err());
}

#[test]
fn stale_permissions_expiry_and_revocation_invalidate_a_visible_dialog() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path();
    let bytes = archive(ID, "1.1.0");
    let (proof, store, key) = signed(&bytes, state);
    let review = || Review::prepare(proof.clone(), bytes.clone(), &store, state, NOW).unwrap();
    assert!(review().reopen(&store, state, NOW + 3700).is_err());
    let stale = review();
    let other = d.path().join("older");
    std::fs::create_dir(&other).unwrap();
    let older = archive(ID, "1.0.0");
    let source = d.path().join("previous.zip");
    std::fs::write(&source, older).unwrap();
    extract_extension_zip(&source, &other).unwrap();
    store.install_with_consent(&other).unwrap();
    assert!(stale.reopen(&store, state, NOW + 1).is_err());
    let updated = review();
    assert!(updated.previous.is_some());
    let mut next = proof.catalog.payload.clone();
    next.seq += 1;
    next.revoked.push(RevocationEntry {
        id: ID.into(),
        versions: RevokedVersions::All,
        reason: "test withdrawal".into(),
        severity: RevocationSeverity::Critical,
    });
    open_trust_store(state, proof.root.clone())
        .unwrap()
        .verify_and_record_catalog(&CatalogEnvelope::sign(&next, &key).unwrap(), NOW + 5)
        .unwrap();
    assert!(updated.reopen(&store, state, NOW + 6).is_err());
    assert_eq!(store.read_grant(ID).unwrap().unwrap().version, "1.0.0");
}

#[test]
fn a_signed_file_still_has_to_match_its_declared_identity_and_bounds() {
    for bytes in [
        archive("community.other", "1.1.0"),
        archive(ID, "1.0.0"),
        b"invalid".to_vec(),
    ] {
        let d = tempfile::tempdir().unwrap();
        let (proof, store, _) = signed(&bytes, d.path());
        assert!(Review::prepare(proof, bytes, &store, d.path(), NOW).is_err());
    }
    let d = tempfile::tempdir().unwrap();
    let mut bytes = archive(ID, "1.1.0");
    let (mut proof, store, _) = signed(&bytes, d.path());
    bytes[10] ^= 1;
    assert!(Review::prepare(proof.clone(), bytes, &store, d.path(), NOW).is_err());
    proof.entry.size_bytes = MAX_DOWNLOAD as u64 + 1;
    assert!(limit(&proof.entry).is_err());
    proof.entry.size_bytes = 0;
    assert_eq!(limit(&proof.entry).unwrap(), MAX_DOWNLOAD);
    proof.entry.kind = AddonKind::Pack;
    assert!(limit(&proof.entry).is_err());
}

#[test]
fn compare_release_precedence_not_lexicographic_order_or_build_suffixes() {
    assert!(is_update("1.9.9", "1.10.0"));
    assert!(is_update("1.0.0-rc.1", "1.0.0"));
    assert!(!is_update("1.0.0+1", "1.0.0+2"));
    assert!(!is_update("1.0.0", "0.9.1"));
    assert!(!is_update("development", "1.1.0"));
}

#[test]
fn extension_download_slot_releases_on_cancel() {
    let active = Pending::acquire().unwrap();
    assert!(Pending::acquire().is_none());
    drop(active);
    assert!(Pending::acquire().is_some());
}

/// Compare the same ZIP on the same filesystem. Neither path grants permissions.
#[test]
#[ignore = "manual signed review timings"]
fn measure_catalog_review() {
    let d = tempfile::tempdir().unwrap();
    let bytes = archive(ID, "1.1.0");
    let state = d.path();
    let (proof, store, _) = signed(&bytes, state);
    let path = state.join("sample.irori-ext.zip");
    std::fs::write(&path, &bytes).unwrap();
    let mut local = Vec::new();
    let mut catalog = Vec::new();
    let mut approve = Vec::new();
    for round in 0..26 {
        let t = std::time::Instant::now();
        let candidate = irori_extensions::inspect_local_extension(&path, &store).unwrap();
        candidate.cleanup();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        let review = Review::prepare(proof.clone(), bytes.clone(), &store, state, NOW).unwrap();
        let second = t.elapsed();
        let t = std::time::Instant::now();
        drop(review.reopen(&store, state, NOW + 1).unwrap());
        if round > 0 {
            approve.push(t.elapsed());
            local.push(first);
            catalog.push(second);
        }
    }
    local.sort();
    catalog.sort();
    approve.sort();
    println!(
        "{} bytes: local {:?}, signed review {:?}, recheck {:?}",
        bytes.len(),
        local[12],
        catalog[12],
        approve[12]
    );
}
