use super::*;
use crate::catalog::resolver::project_for;
use semver::Version;
use serde_json::{Value, json};
use std::fs;

const BACKLOG: &str = "irori.backlog";

fn entry(version: &str, signer: &Ed25519SigningKey) -> CatalogPackEntry {
    let mut e = make_entry(BACKLOG, version, version.as_bytes(), signer, None);
    e.kind = AddonKind::Extension;
    e.targets.clear();
    e
}

fn release(version: &str, signer: &Ed25519SigningKey, irori: &str) -> Value {
    json!({
        "entry": entry(version, signer), "irori": irori,
        "api_version": 1, "platforms": ["linux", "macos", "windows"]
    })
}

fn payload(signer: &Ed25519SigningKey) -> Value {
    json!({
        "seq": 17, "issued_at": BASE_NOW - 30, "expires_at": BASE_NOW + 600,
        "key_id": "cat-2026", "packs": [entry("1.0.0", signer)],
        "releases": [
            release("1.0.1", signer, ">=1.0.0"),
            release("2.0.0", signer, ">=2.0.0")
        ]
    })
}

fn envelope(raw: &Value, signer: &Ed25519SigningKey) -> CatalogEnvelope {
    let payload = raw.to_string();
    let signature = signer.sign(SignatureDomain::Catalog, payload.as_bytes());
    CatalogEnvelope {
        key_id: "cat-2026".into(),
        signature: signature.to_base64(),
        payload,
    }
}

fn setup() -> (tempfile::TempDir, Ed25519SigningKey, AddonsTrustStore) {
    let tmp = tempfile::tempdir().unwrap();
    let root = Ed25519SigningKey::generate_ephemeral().unwrap();
    let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
    let trust =
        AddonsTrustStore::from_state_dir(tmp.path(), bootstrap_root(&root, &signer)).unwrap();
    (tmp, signer, trust)
}

#[test]
fn legacy_and_new_clients_resolve_the_same_signed_payload_in_either_order() {
    let (_dir, signer, trust) = setup();
    let mut raw = payload(&signer);
    for _ in 0..2 {
        let signed = envelope(&raw, &signer);
        // This is the original v1 reader. It ignores additional releases.
        let old: CatalogPayload = serde_json::from_str(&signed.payload).unwrap();
        assert_eq!(old.packs, vec![entry("1.0.0", &signer)]);
        let view = verify_catalog_envelope(trust.state(), &signed, BASE_NOW).unwrap();
        assert_eq!(view.envelope, signed);
        assert_eq!(view.payload.packs, vec![entry("1.0.1", &signer)]);
        let future = project_for(&signed.payload, &Version::new(2, 1, 0), "linux").unwrap();
        assert_eq!(future.packs, vec![entry("2.0.0", &signer)]);
        raw["releases"].as_array_mut().unwrap().reverse();
    }
    raw["packs"] = json!([]);
    let old: CatalogPayload = serde_json::from_value(raw.clone()).unwrap();
    assert!(old.packs.is_empty());
    let current = project_for(&raw.to_string(), &Version::new(1, 7, 1), "linux").unwrap();
    assert_eq!(current.packs, vec![entry("1.0.1", &signer)]);
}

#[test]
fn incompatible_requirements_are_never_offered_and_advisories_do_not_downgrade() {
    let (_dir, signer, _) = setup();
    let mut raw = payload(&signer);
    let mut wrong_api = release("3.0.0", &signer, "*");
    wrong_api["api_version"] = json!(2);
    let mut windows_only = release("1.0.7", &signer, "*");
    windows_only["platforms"] = json!(["windows"]);
    raw["releases"].as_array_mut().unwrap().extend([
        wrong_api,
        windows_only,
        release("1.0.11-rc.1", &signer, "*"),
        release("1.0.10", &signer, "*"),
        release("1.0.9", &signer, "*"),
    ]);
    raw["revoked"] = json!([{
        "id": BACKLOG, "severity": "advisory", "versions": ["1.0.10"], "reason": "advisory"
    }]);
    let selected = |raw: &Value, platform: &str| {
        project_for(&raw.to_string(), &Version::new(1, 7, 1), platform)
            .unwrap()
            .packs
    };
    assert_eq!(selected(&raw, "linux"), vec![entry("1.0.10", &signer)]);
    raw["revoked"][0]["severity"] = json!("critical");
    assert_eq!(selected(&raw, "linux"), vec![entry("1.0.9", &signer)]);
    raw["revoked"][0]["versions"] = json!(["1.0.10", "1.0.9"]);
    assert_eq!(selected(&raw, "linux"), vec![entry("1.0.1", &signer)]);
    assert_eq!(selected(&raw, "windows"), vec![entry("1.0.7", &signer)]);
    raw["packs"] = json!([]);
    raw["revoked"][0]["versions"] = json!("*");
    assert!(selected(&raw, "linux").is_empty());
}

#[test]
fn conflicts_unknown_constraints_and_ambiguous_versions_fail_closed() {
    let (_dir, signer, trust) = setup();
    for (key, value) in [
        ("api_version", json!(0)),
        ("irori", json!("=>one")),
        ("platforms", json!([])),
        ("unknown_constraint", json!(true)),
    ] {
        let mut raw = payload(&signer);
        raw["releases"][0][key] = value;
        assert!(
            verify_catalog_envelope(trust.state(), &envelope(&raw, &signer), BASE_NOW).is_err()
        );
    }
    for (key, value) in [
        ("version", json!("1.0.1+other")),
        ("version", json!("1.0.0")),
        ("version", json!("2.0")),
        ("kind", json!("pack")),
        ("author", json!("someone else")),
        ("size_bytes", json!(0)),
    ] {
        let mut raw = payload(&signer);
        raw["releases"][1]["entry"][key] = value;
        assert!(
            verify_catalog_envelope(trust.state(), &envelope(&raw, &signer), BASE_NOW).is_err()
        );
    }
    let mut raw = payload(&signer);
    raw["packs"]
        .as_array_mut()
        .unwrap()
        .push(json!(entry("1.0.8", &signer)));
    let ambiguous: CatalogPayload = serde_json::from_value(raw.clone()).unwrap();
    assert!(ambiguous.find_pack(BACKLOG).is_none());
    assert!(verify_catalog_envelope(trust.state(), &envelope(&raw, &signer), BASE_NOW).is_err());
}

#[test]
fn only_newer_stable_semver_of_the_same_kind_and_id_is_an_update() {
    let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
    let mut installed = InstalledAddonRef {
        id: BACKLOG.into(),
        kind: AddonKind::Extension,
        version: "1.9.0+old".into(),
    };
    for blocked in ["1.9.0+different", "1.8.0", "2.0.0-beta", "invalid"] {
        assert!(!entry(blocked, &signer).is_update_for(&installed));
    }
    let newer = entry("1.10.0", &signer);
    assert!(newer.is_update_for(&installed));
    installed.kind = AddonKind::Pack;
    assert!(!newer.is_update_for(&installed));
    installed.kind = AddonKind::Extension;
    installed.id = "other.id".into();
    assert!(!newer.is_update_for(&installed));
}

#[test]
fn approval_pins_payload_hash_sequence_identity_and_size_to_reviewed_bytes() {
    let (_dir, signer, mut trust) = setup();
    let mut raw = payload(&signer);
    let signed = envelope(&raw, &signer);
    let view = trust.verify_and_record_catalog(&signed, BASE_NOW).unwrap();
    let chosen = entry("1.0.1", &signer);
    let exact = view
        .payload
        .find_exact(chosen.kind, BACKLOG, &chosen.version, &chosen.sha256);
    assert_eq!(exact, Some(&chosen));
    assert!(
        view.payload
            .find_exact(AddonKind::Pack, BACKLOG, "1.0.1", &chosen.sha256)
            .is_none()
    );
    assert!(
        view.payload
            .find_exact(chosen.kind, BACKLOG, "1.0.1", "wrong")
            .is_none()
    );
    let verify = |e: &CatalogPackEntry, bytes: &[u8]| {
        trust.verify_package_download(&view, e, bytes, BASE_NOW + 1)
    };
    assert!(verify(&chosen, b"1.0.1").is_ok());
    assert!(verify(&chosen, b"1.0.").is_err());
    assert!(verify(&chosen, b"1.0.2").is_err());
    for denied in ["1.0.0", "2.0.0"] {
        assert!(verify(&entry(denied, &signer), denied.as_bytes()).is_err());
    }
    let mut edited = view.clone();
    edited.payload.packs[0].author = "other".into();
    assert!(trust.authorize_entry(&edited, &chosen, BASE_NOW).is_err());
    raw["releases"][0]["entry"]["size_bytes"] = json!(6);
    let mut stale = trust.clone();
    assert!(
        trust
            .verify_and_record_catalog(&envelope(&raw, &signer), BASE_NOW)
            .is_err()
    );
    raw["seq"] = json!(18);
    let updated = trust
        .verify_and_record_catalog(&envelope(&raw, &signer), BASE_NOW)
        .unwrap();
    assert!(
        trust
            .verify_package_download(&updated, &updated.payload.packs[0], b"1.0.1", BASE_NOW)
            .is_err()
    );
    assert!(matches!(
        stale.authorize_entry(&view, &chosen, BASE_NOW),
        Err(CatalogError::SequenceDowngrade { .. })
    ));
    assert!(stale.verify_and_record_catalog(&signed, BASE_NOW).is_err());
}

#[test]
fn cached_cards_expire_for_approval_and_revocations_survive_a_damaged_cache() {
    let (dir, signer, mut trust) = setup();
    assert_eq!(trust.cached_catalog(BASE_NOW).unwrap(), None);
    let mut raw = payload(&signer);
    raw["revoked"] = json!([{
        "id": BACKLOG, "severity": "critical", "versions": ["1.0.0"], "reason": "withdrawn"
    }]);
    let signed = envelope(&raw, &signer);
    let view = trust.verify_and_record_catalog(&signed, BASE_NOW).unwrap();
    let reopen = || AddonsTrustStore::from_embedded(dir.path(), None).unwrap();
    let offline = reopen();
    assert_eq!(
        offline.cached_catalog(BASE_NOW + 1).unwrap(),
        Some((view.clone(), false))
    );
    let expired = BASE_NOW + 601;
    assert_eq!(
        offline.cached_catalog(expired).unwrap(),
        Some((view.clone(), true))
    );
    assert!(matches!(
        offline.authorize_entry(&view, &view.payload.packs[0], expired),
        Err(CatalogError::ExpiredSnapshot { .. })
    ));
    let cache = offline.path().with_extension("catalog.json");
    let mut changed = signed;
    changed.payload.push(' ');
    fs::write(&cache, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(reopen().cached_catalog(BASE_NOW).is_err());
    fs::File::create(&cache)
        .unwrap()
        .set_len(MAX_CATALOG_ENVELOPE_BYTES as u64 + 1)
        .unwrap();
    assert!(reopen().cached_catalog(BASE_NOW).is_err());
    fs::remove_file(&cache).unwrap();
    assert_eq!(reopen().cached_catalog(BASE_NOW).unwrap(), None);
    assert!(
        find_critical_revocation(BACKLOG, "1.0.0", &reopen().state().cached_revocations).is_some()
    );
}

#[test]
fn rotation_requires_distinct_keys_and_an_overlap_for_every_new_catalog_signer() {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
    let initial = bootstrap_root(&root_key, &signer);
    let state = AddonsTrustState::from_bootstrap_root(initial.clone()).unwrap();
    let check = |root: &RootPayload| {
        let envelope = RootEnvelope::sign(root, &[("root-2026", &root_key)]).unwrap();
        verify_root_envelope(&state, &envelope, BASE_NOW)
    };
    let next = RootPayload {
        version: 2,
        ..initial
    };
    let mut alias = next.clone();
    alias.root_keys.push(TrustedKey {
        key_id: "alias".into(),
        ..next.root_keys[0].clone()
    });
    alias.threshold = 2;
    assert!(matches!(
        check(&alias),
        Err(CatalogError::InvalidRootMetadata(_))
    ));

    let replacement = Ed25519SigningKey::generate_ephemeral().unwrap();
    let mut reused = next.clone();
    reused.catalog_keys[0].public_key = replacement.public_key().to_base64();
    assert!(matches!(
        check(&reused),
        Err(CatalogError::InvalidRootMetadata(_))
    ));

    let mut mixed = next;
    mixed.catalog_keys.push(TrustedKey::from_public_key(
        "cat-2027",
        &replacement.public_key(),
        BASE_NOW,
        BASE_NOW + 700 * DAY,
    ));
    assert!(check(&mixed).is_ok());
    let short = Ed25519SigningKey::generate_ephemeral().unwrap();
    mixed.catalog_keys.push(TrustedKey::from_public_key(
        "cat-2028",
        &short.public_key(),
        BASE_NOW,
        BASE_NOW + 30 * DAY,
    ));
    assert!(matches!(
        check(&mixed),
        Err(CatalogError::InsufficientKeyOverlap { .. })
    ));
}

#[test]
fn interrupted_snapshot_writes_never_advance_an_in_memory_handle() {
    let (dir, signer, mut trust) = setup();
    let raw = payload(&signer);
    let signed = envelope(&raw, &signer);
    let snapshot = trust.state().clone();
    // Simulate an unwritable destination without requiring unprivileged I/O.
    fs::create_dir(dir.path().join(ADDONS_TRUST_FILE_NAME)).unwrap();
    assert!(matches!(
        trust.verify_and_record_catalog(&signed, BASE_NOW),
        Err(CatalogError::TrustStoreIo(_))
    ));
    assert_eq!(trust.state(), &snapshot);
    assert!(trust.cached_catalog(BASE_NOW).unwrap().is_none());
}

#[test]
fn simultaneous_approvals_cannot_both_record_conflicting_snapshots() {
    let (dir, signer, trust) = setup();
    let first = payload(&signer);
    let mut alternate = first.clone();
    alternate["releases"][0]["entry"]["name"] = json!("different signed offer");
    let candidates = [envelope(&first, &signer), envelope(&alternate, &signer)];
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let handles = candidates.each_ref().map(|candidate| {
            let mut handle = trust.clone();
            let barrier = &gate;
            scope.spawn(move || {
                barrier.wait();
                handle.verify_and_record_catalog(candidate, BASE_NOW)
            })
        });
        let outcomes = handles.map(|h| h.join().unwrap());
        let winner = outcomes
            .iter()
            .find_map(|result| result.as_ref().ok())
            .unwrap();
        assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
        let reopened = AddonsTrustStore::from_embedded(dir.path(), None).unwrap();
        assert_eq!(
            reopened.cached_catalog(BASE_NOW).unwrap(),
            Some((winner.clone(), false))
        );
    });
}
