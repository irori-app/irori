//! Signed Community Catalog client (`catalog.json`, `root.json` key rotation,
//! anti-downgrade `addons_trust.json`, post-install revocations, Quick Peek
//! seed extraction, and unsigned `metrics.json` merge).

pub mod metrics;
pub(crate) mod requirements;
pub mod revocation;
pub mod trust;
pub mod types;

pub use metrics::{
    CatalogEntryWithMetrics, MetricsSnapshot, PackMetrics, merge_catalog_metrics,
    parse_metrics_bytes,
};
pub use revocation::{
    InstalledAddonRef, RevocationAction, RevocationEntry, RevocationEvaluation, RevocationMatch,
    RevocationNoticePayload, RevocationSeverity, RevokedVersions, evaluate_revocations,
    find_critical_revocation, parse_revocation_entries_bytes, should_run_periodic_revocation_check,
};
pub use trust::{
    AddonsTrustState, AddonsTrustStore, check_timestamp_window, parse_catalog_envelope_bytes,
    parse_root_envelope_bytes, verify_catalog_envelope, verify_root_envelope,
};
pub use types::{
    ADDONS_TRUST_FILE_NAME, AddonKind, CATALOG_BASE_URL, CLOCK_SKEW_TOLERANCE_SECS,
    CatalogEnvelope, CatalogError, CatalogPackEntry, CatalogPayload, EnvelopeSignature,
    MAX_CATALOG_ENVELOPE_BYTES, MAX_METRICS_BYTES, MAX_ROOT_ENVELOPE_BYTES, MIN_KEY_OVERLAP_SECS,
    RootEnvelope, RootPayload, TrustedKey, VerifiedCatalog,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use irori_core::NoticeLevel;

    use super::*;
    use crate::PacksService;
    use crate::crypto::{Ed25519SigningKey, SignatureDomain, verify_ed25519, verify_package_bytes};
    use crate::manifest::{PackTarget, ThemeModePref, ThemeSeed};

    const DAY: i64 = 24 * 60 * 60;
    const BASE_NOW: i64 = 1_800_000_000;

    fn sample_seed() -> ThemeSeed {
        ThemeSeed {
            mode: ThemeModePref::Dark,
            background: "#121016".into(),
            surface: "#1c1824".into(),
            foreground: "#f3effa".into(),
            accent: "#ff6b2c".into(),
            highlight: Some("#ff8e53".into()),
        }
    }

    fn make_entry(
        id: &str,
        version: &str,
        archive_bytes: &[u8],
        signer: &Ed25519SigningKey,
        seed: Option<ThemeSeed>,
    ) -> CatalogPackEntry {
        let (sha256, sig) = signer.sign_package_bytes(archive_bytes);
        CatalogPackEntry {
            id: id.into(),
            name: format!("Pack {id}"),
            version: version.into(),
            description: "Community test pack".into(),
            author: "tester".into(),
            kind: AddonKind::Pack,
            targets: vec![PackTarget::Desktop, PackTarget::Bigpicture],
            download_url: format!("{CATALOG_BASE_URL}/packs/{id}-{version}.irori-pack.zip"),
            sha256,
            package_signature: sig.to_base64(),
            package_key_id: None,
            size_bytes: archive_bytes.len() as u64,
            seed,
            preview_url: None,
            details: None,
            tags: vec!["dark".into()],
            l10n: BTreeMap::new(),
        }
    }

    fn bootstrap_root(
        root_key: &Ed25519SigningKey,
        catalog_key: &Ed25519SigningKey,
    ) -> RootPayload {
        RootPayload {
            version: 1,
            issued_at: BASE_NOW - 10 * DAY,
            expires_at: BASE_NOW + 900 * DAY,
            root_keys: vec![TrustedKey::from_public_key(
                "root-2026",
                &root_key.public_key(),
                BASE_NOW - 30 * DAY,
                BASE_NOW + 1200 * DAY,
            )],
            catalog_keys: vec![TrustedKey::from_public_key(
                "cat-2026",
                &catalog_key.public_key(),
                BASE_NOW - 30 * DAY,
                BASE_NOW + 700 * DAY,
            )],
            threshold: 1,
        }
    }

    #[test]
    fn ed25519_domain_separation_rejects_cross_domain_signatures() {
        let key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let pk = key.public_key();
        let payload = b"{\"seq\":42}";

        let catalog_sig = key.sign(SignatureDomain::Catalog, payload);
        assert!(verify_ed25519(&pk, SignatureDomain::Catalog, payload, &catalog_sig).is_ok());
        assert!(verify_ed25519(&pk, SignatureDomain::Package, payload, &catalog_sig).is_err());
        assert!(verify_ed25519(&pk, SignatureDomain::Root, payload, &catalog_sig).is_err());

        let pkg_bytes = b"fake-zip-archive-bytes";
        let (sha256, pkg_sig) = key.sign_package_bytes(pkg_bytes);
        assert!(verify_package_bytes(&pk, pkg_bytes, &sha256, &pkg_sig).is_ok());
        // Package signature over digest must not verify under Catalog domain.
        let digest = crate::crypto::sha256_bytes(pkg_bytes);
        assert!(verify_ed25519(&pk, SignatureDomain::Catalog, &digest, &pkg_sig).is_err());
        // Tampered package bytes fail SHA-256 verification.
        assert!(verify_package_bytes(&pk, b"tampered", &sha256, &pkg_sig).is_err());
    }

    #[test]
    fn release_root_can_bootstrap() {
        let dir = tempfile::tempdir().unwrap();
        let store = AddonsTrustStore::from_release(dir.path());
        if option_env!("IRORI_ADDONS_ROOT_JSON").is_none_or(str::is_empty) {
            assert!(matches!(store, Err(CatalogError::MissingTrustRoot)));
            return;
        }
        let Ok(store) = store else {
            panic!("invalid embedded public catalog root");
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let state = store.state();
        let (start, end) = state.root_validity.unwrap();
        assert!((start..=end).contains(&now), "inactive release root");
        assert!(
            state
                .root_keys
                .iter()
                .filter(|key| key.is_active_at(now))
                .count()
                >= state.root_threshold,
            "too few active root keys"
        );
        assert!(
            state
                .catalog_keys
                .iter()
                .any(|key| state.active_catalog_key(&key.key_id, now).is_ok()),
            "no active catalog key"
        );
        assert_eq!(state.last_seen_seq, 0);
        assert!(!store.path().exists());
    }

    #[test]
    fn clean_release_bootstrap_is_offline_bounded_and_preserves_rotation() {
        let tmp = tempfile::tempdir().unwrap();
        let open = |raw| AddonsTrustStore::from_embedded(tmp.path(), raw);
        assert!(matches!(open(None), Err(CatalogError::MissingTrustRoot)));
        assert!(matches!(
            open(Some(" ")),
            Err(CatalogError::MissingTrustRoot)
        ));
        assert!(matches!(
            open(Some("{}")),
            Err(CatalogError::MalformedJson { .. })
        ));
        let large = "x".repeat(MAX_ROOT_ENVELOPE_BYTES + 1);
        assert!(matches!(
            open(Some(&large)),
            Err(CatalogError::PayloadTooLarge { .. })
        ));
        assert!(!tmp.path().join(ADDONS_TRUST_FILE_NAME).exists());
        let a = Ed25519SigningKey::generate_ephemeral().unwrap();
        let b = Ed25519SigningKey::generate_ephemeral().unwrap();
        let root = bootstrap_root(&a, &b);
        let encoded = serde_json::to_string(&root).unwrap();
        let mut store = open(Some(&encoded)).unwrap();
        let payload = CatalogPayload {
            seq: 42,
            issued_at: BASE_NOW - 30,
            expires_at: BASE_NOW + 120,
            key_id: "cat-2026".into(),
            revoked: vec![],
            packs: vec![],
        };
        let envelope = CatalogEnvelope::sign(&payload, &b).unwrap();
        store
            .verify_and_record_catalog(&envelope, BASE_NOW)
            .unwrap();
        let newer = RootPayload {
            version: 2,
            ..root.clone()
        };
        let v2 = serde_json::to_string(&newer).unwrap();
        open(Some(&v2)).unwrap().save().unwrap();
        for reopened in [open(None).unwrap(), open(Some(&encoded)).unwrap()] {
            assert_eq!(reopened.state().root_version, 2);
            assert_eq!(reopened.state().last_seen_seq, 42);
        }
        let expired = RootPayload {
            version: 3,
            expires_at: BASE_NOW - 1,
            ..root
        };
        let json = serde_json::to_string(&expired).unwrap();
        assert!(matches!(
            open(Some(&json))
                .unwrap()
                .verify_and_record_catalog(&envelope, BASE_NOW),
            Err(CatalogError::ExpiredSnapshot { .. })
        ));
        let mut bad = envelope.clone();
        bad.signature.clear();
        assert!(
            open(None)
                .unwrap()
                .verify_and_record_catalog(&bad, BASE_NOW)
                .is_err()
        );
        assert_eq!(open(None).unwrap().state().last_seen_seq, 42);
    }

    #[test]
    fn catalog_anti_downgrade_persists_last_seen_seq_in_addons_trust_json() {
        let tmp = tempfile::tempdir().unwrap();
        let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let root = bootstrap_root(&root_key, &cat_key);

        let mut store = AddonsTrustStore::from_state_dir(tmp.path(), root.clone()).unwrap();
        let pkg = b"zip-payload-v1";
        let entry = make_entry(
            "community.ember",
            "1.0.0",
            pkg,
            &cat_key,
            Some(sample_seed()),
        );
        let cat_v5 = CatalogPayload {
            seq: 5,
            issued_at: BASE_NOW - 60,
            expires_at: BASE_NOW + 3600,
            key_id: "cat-2026".into(),
            revoked: vec![],
            packs: vec![entry.clone()],
        };
        let env_v5 = CatalogEnvelope::sign(&cat_v5, &cat_key).unwrap();
        let verified = store.verify_and_record_catalog(&env_v5, BASE_NOW).unwrap();
        assert_eq!(verified.payload.seq, 5);
        assert!(tmp.path().join(ADDONS_TRUST_FILE_NAME).is_file());
        assert!(
            store
                .verify_package_download(&verified, &entry, pkg, BASE_NOW)
                .is_ok()
        );

        assert!(matches!(
            store.verify_package_download(&verified, &entry, pkg, BASE_NOW + 3601),
            Err(CatalogError::ExpiredSnapshot { .. })
        ));
        let mut different = entry.clone();
        different.author = "Someone else".into();
        assert!(
            store
                .verify_package_download(&verified, &different, pkg, BASE_NOW)
                .is_err()
        );

        // Reload from disk and verify seq 4 is rejected as downgrade.
        let mut reloaded = AddonsTrustStore::from_state_dir(tmp.path(), root).unwrap();
        assert_eq!(reloaded.state().last_seen_seq, 5);
        let cat_v4 = CatalogPayload {
            seq: 4,
            ..cat_v5.clone()
        };
        let env_v4 = CatalogEnvelope::sign(&cat_v4, &cat_key).unwrap();
        let err = reloaded
            .verify_and_record_catalog(&env_v4, BASE_NOW)
            .unwrap_err();
        assert_eq!(
            err,
            CatalogError::SequenceDowngrade {
                last_seen_seq: 5,
                got_seq: 4,
            }
        );

        // seq 6 succeeds and updates persisted watermark.
        let cat_v6 = CatalogPayload { seq: 6, ..cat_v5 };
        let env_v6 = CatalogEnvelope::sign(&cat_v6, &cat_key).unwrap();
        assert!(
            reloaded
                .verify_and_record_catalog(&env_v6, BASE_NOW)
                .is_ok()
        );
        assert_eq!(reloaded.state().last_seen_seq, 6);
        // A late worker holding seq 5 cannot revert a newer persisted seq 6.
        assert!(matches!(
            store.save(),
            Err(CatalogError::SequenceDowngrade { .. })
        ));
        assert!(matches!(
            reloaded.verify_package_download(&verified, &entry, pkg, BASE_NOW),
            Err(CatalogError::SequenceDowngrade { .. })
        ));
    }

    #[test]
    fn root_rotation_enforces_18_month_dual_key_overlap_and_accepts_both_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let cat_old = Ed25519SigningKey::generate_ephemeral().unwrap();
        let cat_new = Ed25519SigningKey::generate_ephemeral().unwrap();
        let root_v1 = bootstrap_root(&root_key, &cat_old);
        let mut store = AddonsTrustStore::from_state_dir(tmp.path(), root_v1.clone()).unwrap();

        // Overlap of only 300 days (< 18 months) MUST be rejected.
        let short_overlap_root = RootPayload {
            version: 2,
            issued_at: BASE_NOW,
            expires_at: BASE_NOW + 1200 * DAY,
            root_keys: root_v1.root_keys.clone(),
            catalog_keys: vec![
                TrustedKey::from_public_key(
                    "cat-2026",
                    &cat_old.public_key(),
                    BASE_NOW - 30 * DAY,
                    BASE_NOW + 300 * DAY,
                ),
                TrustedKey::from_public_key(
                    "cat-2027",
                    &cat_new.public_key(),
                    BASE_NOW,
                    BASE_NOW + 1100 * DAY,
                ),
            ],
            threshold: 1,
        };
        let short_env =
            RootEnvelope::sign(&short_overlap_root, &[("root-2026", &root_key)]).unwrap();
        let err = store.apply_root_rotation(&short_env, BASE_NOW).unwrap_err();
        assert!(
            matches!(err, CatalogError::InsufficientKeyOverlap { .. }),
            "expected InsufficientKeyOverlap, got {err:?}"
        );

        // Overlap of 560 days (>= 18 months) succeeds.
        let valid_rotation = RootPayload {
            version: 2,
            issued_at: BASE_NOW,
            expires_at: BASE_NOW + 1200 * DAY,
            root_keys: root_v1.root_keys.clone(),
            catalog_keys: vec![
                TrustedKey::from_public_key(
                    "cat-2026",
                    &cat_old.public_key(),
                    BASE_NOW - 30 * DAY,
                    BASE_NOW + 560 * DAY,
                ),
                TrustedKey::from_public_key(
                    "cat-2027",
                    &cat_new.public_key(),
                    BASE_NOW,
                    BASE_NOW + 1200 * DAY,
                ),
            ],
            threshold: 1,
        };
        let valid_env = RootEnvelope::sign(&valid_rotation, &[("root-2026", &root_key)]).unwrap();
        store.apply_root_rotation(&valid_env, BASE_NOW).unwrap();
        assert_eq!(store.state().root_version, 2);

        // During the dual-key overlap window, catalogs signed by either key verify.
        let cat_by_old = CatalogPayload {
            seq: 10,
            issued_at: BASE_NOW,
            expires_at: BASE_NOW + 3600,
            key_id: "cat-2026".into(),
            revoked: vec![],
            packs: vec![],
        };
        let env_old = CatalogEnvelope::sign(&cat_by_old, &cat_old).unwrap();
        assert!(store.verify_and_record_catalog(&env_old, BASE_NOW).is_ok());

        let cat_by_new = CatalogPayload {
            seq: 11,
            issued_at: BASE_NOW + 10,
            expires_at: BASE_NOW + 3600,
            key_id: "cat-2027".into(),
            revoked: vec![],
            packs: vec![],
        };
        let env_new = CatalogEnvelope::sign(&cat_by_new, &cat_new).unwrap();
        assert!(
            store
                .verify_and_record_catalog(&env_new, BASE_NOW + 10)
                .is_ok()
        );

        // Replaying root version 2 or 1 is rejected as RootVersionDowngrade.
        let replay_err = store.apply_root_rotation(&valid_env, BASE_NOW).unwrap_err();
        assert_eq!(
            replay_err,
            CatalogError::RootVersionDowngrade {
                current_version: 2,
                got_version: 2,
            }
        );
    }

    #[test]
    fn distinguishes_clock_skew_from_expired_snapshot_and_preserves_offline_installed_packs() {
        let tmp = tempfile::tempdir().unwrap();
        let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let state =
            AddonsTrustState::from_bootstrap_root(bootstrap_root(&root_key, &cat_key)).unwrap();

        let payload = CatalogPayload {
            seq: 1,
            issued_at: BASE_NOW,
            expires_at: BASE_NOW + 3600,
            key_id: "cat-2026".into(),
            revoked: vec![],
            packs: vec![],
        };
        let env = CatalogEnvelope::sign(&payload, &cat_key).unwrap();

        // Within 5-minute tolerance is accepted.
        assert!(verify_catalog_envelope(&state, &env, BASE_NOW - 299).is_ok());

        // More than 5 minutes behind issued_at -> distinct ClockSkew error.
        let skew_err = verify_catalog_envelope(&state, &env, BASE_NOW - 301).unwrap_err();
        assert_eq!(
            skew_err,
            CatalogError::ClockSkew {
                now: BASE_NOW - 301,
                issued_at: BASE_NOW,
                skew_secs: 301,
            }
        );

        // Past expires_at -> distinct ExpiredSnapshot error.
        let exp_err = verify_catalog_envelope(&state, &env, BASE_NOW + 3601).unwrap_err();
        assert_eq!(
            exp_err,
            CatalogError::ExpiredSnapshot {
                now: BASE_NOW + 3601,
                expires_at: BASE_NOW + 3600,
                expired_for_secs: 1,
            }
        );

        // Offline already-installed packs never expire regardless of expired catalog.
        let pack_dir = tmp.path().join("packs").join("community.offline");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(
            pack_dir.join("manifest.json"),
            r##"{
                "manifest_version": 2,
                "id": "community.offline",
                "name": "Offline Pack",
                "version": "1.0.0",
                "seed": {
                    "background": "#121016",
                    "surface": "#1c1824",
                    "foreground": "#f3effa",
                    "accent": "#ff6b2c"
                }
            }"##,
        )
        .unwrap();
        let packs_svc = PacksService::new(tmp.path().join("packs"));
        let installed = packs_svc.list_installed();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].manifest.id, "community.offline");
    }

    #[test]
    fn post_install_revocations_match_wildcard_and_semver_and_emit_notice_payloads() {
        let revocations_json = r#"[
            {
                "id": "community.bad-ext",
                "versions": "*",
                "severity": "critical",
                "reason": "Credential exfiltration detected"
            },
            {
                "id": "community.glitch-pack",
                "versions": ["1.2.0", "1.2.1-beta.1"],
                "severity": "advisory",
                "reason": "Contrast regression on light cards"
            }
        ]"#;
        let revocations: Vec<RevocationEntry> = serde_json::from_str(revocations_json).unwrap();

        // Non-"*" bare string must be rejected to prevent accidental wildcard bypass.
        assert!(
            serde_json::from_str::<RevocationEntry>(
                r#"{"id":"a.b","versions":"1.0.0","severity":"critical","reason":"x"}"#
            )
            .is_err()
        );

        let installed = vec![
            InstalledAddonRef {
                id: "community.bad-ext".into(),
                version: "2.4.0".into(),
                kind: AddonKind::Extension,
            },
            InstalledAddonRef {
                id: "community.glitch-pack".into(),
                version: "v1.2.0+build.9".into(),
                kind: AddonKind::Pack,
            },
            InstalledAddonRef {
                id: "community.glitch-pack".into(),
                version: "1.3.0".into(),
                kind: AddonKind::Pack,
            },
        ];

        let eval = evaluate_revocations(&installed, &revocations);
        assert_eq!(eval.matches.len(), 2);

        let critical = &eval.matches[0];
        assert_eq!(
            critical.action,
            RevocationAction::DisableAddon {
                id: "community.bad-ext".into(),
                kind: AddonKind::Extension,
                preserve_games_and_userdata: true,
            }
        );
        assert!(critical.notice_payload.disabled);
        assert!(critical.notice_payload.preserve_games_and_userdata);
        let crit_notice = critical.to_notice();
        assert_eq!(crit_notice.level, NoticeLevel::Error);
        assert!(crit_notice.title.contains("community.bad-ext"));

        let advisory = &eval.matches[1];
        assert_eq!(advisory.action, RevocationAction::AdviseOnly);
        assert!(!advisory.notice_payload.disabled);
        let adv_notice = advisory.to_notice();
        assert_eq!(adv_notice.level, NoticeLevel::Warning);

        assert_eq!(eval.critical_disable_actions().len(), 1);
        assert_eq!(eval.notices().len(), 2);

        assert!(should_run_periodic_revocation_check(
            true, &installed, false
        ));
        assert!(!should_run_periodic_revocation_check(
            false, &installed, false
        ));
        assert!(!should_run_periodic_revocation_check(
            true, &installed, true
        ));
        assert!(!should_run_periodic_revocation_check(
            true,
            &installed[1..],
            false
        ));
    }

    #[test]
    fn quick_peek_extracts_seed_without_zip_and_metrics_merge_preserves_signature() {
        let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
        let state =
            AddonsTrustState::from_bootstrap_root(bootstrap_root(&root_key, &cat_key)).unwrap();

        let entry_ember = make_entry(
            "community.ember-dusk",
            "1.0.0",
            b"ember-zip",
            &cat_key,
            Some(sample_seed()),
        );
        let entry_audio = make_entry(
            "community.deck-clicks",
            "1.1.0",
            b"clicks-zip",
            &cat_key,
            None,
        );
        let payload = CatalogPayload {
            seq: 1,
            issued_at: BASE_NOW - 30,
            expires_at: BASE_NOW + 3600,
            key_id: "cat-2026".into(),
            revoked: vec![],
            packs: vec![entry_ember, entry_audio],
        };
        let env = CatalogEnvelope::sign(&payload, &cat_key).unwrap();
        let verified = verify_catalog_envelope(&state, &env, BASE_NOW).unwrap();

        // Quick Peek extracts ThemeSeed directly from catalog.json without any zip.
        let seed = verified
            .payload
            .quick_peek_seed("community.ember-dusk")
            .unwrap();
        assert_eq!(seed, sample_seed());
        assert!(matches!(
            verified.payload.quick_peek_seed("community.deck-clicks"),
            Err(CatalogError::QuickPeekUnavailable(_))
        ));

        // Merge unsigned metrics.json without touching or breaking the signed envelope.
        let metrics_bytes = br#"{
            "generated_at": 1800000010,
            "packs": {
                "community.ember-dusk": { "downloads": 4210, "upvotes": 389 }
            }
        }"#;
        let metrics = parse_metrics_bytes(metrics_bytes).unwrap();
        let merged = merge_catalog_metrics(&verified, Some(&metrics));
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].entry.id, "community.ember-dusk");
        assert_eq!(
            merged[0].metrics,
            PackMetrics {
                downloads: 4210,
                upvotes: 389,
            }
        );
        assert_eq!(merged[1].entry.id, "community.deck-clicks");
        assert_eq!(merged[1].metrics, PackMetrics::default());

        // Re-verifying the catalog envelope after metrics merge still succeeds.
        assert!(verify_catalog_envelope(&state, &verified.envelope, BASE_NOW).is_ok());
    }

    #[test]
    fn release_details_are_optional_signed_and_bounded() {
        let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
        let mut entry = make_entry("community.ember", "1.0.0", b"zip", &signer, None);
        assert!(
            serde_json::to_value(&entry)
                .unwrap()
                .get("details")
                .is_none()
        );
        let mut details = types::ReleaseDetails {
            license: "MIT".into(),
            changes: "Darker buttons".into(),
            dependencies: vec!["Cloud service".into()],
            ..Default::default()
        };
        entry.details = Some(details.clone());
        assert!(entry.validate().is_ok());
        assert_eq!(
            serde_json::from_slice::<CatalogPackEntry>(&serde_json::to_vec(&entry).unwrap())
                .unwrap(),
            entry
        );
        details.license = "\u{202e}misleading".into();
        entry.details = Some(details);
        assert!(entry.validate().is_err());
        entry.details = Some(types::ReleaseDetails {
            changes: "x".repeat(2049),
            ..Default::default()
        });
        assert!(entry.validate().is_err());
        entry.details = Some(types::ReleaseDetails {
            dependencies: vec!["a".into(); 17],
            ..Default::default()
        });
        assert!(entry.validate().is_err());
    }
}
