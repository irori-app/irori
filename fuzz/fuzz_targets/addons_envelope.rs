#![no_main]

use irori_packs::catalog::{
    AddonKind, AddonsTrustState, InstalledAddonRef, RootPayload, TrustedKey, evaluate_revocations,
    parse_catalog_envelope_bytes, parse_metrics_bytes, parse_revocation_entries_bytes,
    parse_root_envelope_bytes, verify_catalog_envelope, verify_root_envelope,
};
use irori_packs::crypto::{Ed25519PublicKey, Ed25519Signature, SignatureDomain, verify_ed25519};
use libfuzzer_sys::fuzz_target;

const FIXED_NOW: i64 = 1_800_000_000;

fn sample_trust_state() -> Option<AddonsTrustState> {
    let pk = Ed25519PublicKey::from_bytes(&[7u8; 32]).ok()?;
    let root = RootPayload {
        version: 1,
        issued_at: FIXED_NOW - 10_000,
        expires_at: FIXED_NOW + 100_000_000,
        root_keys: vec![TrustedKey::from_public_key(
            "root-fuzz",
            &pk,
            0,
            FIXED_NOW + 100_000_000,
        )],
        catalog_keys: vec![TrustedKey::from_public_key(
            "cat-fuzz",
            &pk,
            0,
            FIXED_NOW + 100_000_000,
        )],
        threshold: 1,
    };
    AddonsTrustState::from_bootstrap_root(root).ok()
}

fuzz_target!(|data: &[u8]| {
    let state = sample_trust_state();

    if let Ok(root_env) = parse_root_envelope_bytes(data)
        && let Some(trust) = state.as_ref()
    {
        let _ = verify_root_envelope(trust, &root_env, FIXED_NOW);
    }

    if let Ok(cat_env) = parse_catalog_envelope_bytes(data)
        && let Some(trust) = state.as_ref()
    {
        let _ = verify_catalog_envelope(trust, &cat_env, FIXED_NOW);
    }

    if let Ok(s) = std::str::from_utf8(data) {
        let _ = Ed25519PublicKey::decode(s);
        let _ = Ed25519Signature::decode(s);
    }

    if data.len() >= 96
        && let (Ok(pk), Ok(sig)) = (
            Ed25519PublicKey::from_bytes(&data[..32]),
            Ed25519Signature::from_bytes(&data[32..96]),
        )
    {
        let payload = &data[96..];
        let _ = verify_ed25519(&pk, SignatureDomain::Catalog, payload, &sig);
        let _ = verify_ed25519(&pk, SignatureDomain::Package, payload, &sig);
        let _ = verify_ed25519(&pk, SignatureDomain::Root, payload, &sig);
    }

    let _ = parse_metrics_bytes(data);

    if let Ok(revocations) = parse_revocation_entries_bytes(data) {
        let installed = [
            InstalledAddonRef {
                id: "community.sample".into(),
                version: "1.0.0".into(),
                kind: AddonKind::Pack,
            },
            InstalledAddonRef {
                id: "community.sample-ext".into(),
                version: "2.1.0-beta.1".into(),
                kind: AddonKind::Extension,
            },
        ];
        let _ = evaluate_revocations(&installed, &revocations);
    }
});
