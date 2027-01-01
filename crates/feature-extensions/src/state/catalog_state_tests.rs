use std::collections::BTreeMap;

use irori_packs::{
    AddonKind, AddonsTrustState, CATALOG_BASE_URL, CatalogEnvelope, CatalogError, CatalogPackEntry,
    CatalogPayload, Ed25519SigningKey, InstalledAddonRef, LocalizedEntry, MetricsSnapshot,
    PackMetrics, PackTarget, PreviewMode, QuickPeekState, RevocationEntry, RevocationSeverity,
    RevokedVersions, RootPayload, ThemeModePref, ThemeSeed, TrialCompareView,
    TrialRollbackSnapshot, TrustedKey, VerifiedCatalog, parse_metrics_bytes,
    verify_catalog_envelope,
};

use super::*;

const DAY: i64 = 24 * 60 * 60;
const BASE_NOW: i64 = 1_800_000_000;

fn sample_seed(accent: &str) -> ThemeSeed {
    ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: accent.into(),
        highlight: None,
    }
}

fn make_entry(
    id: &str,
    name: &str,
    author: &str,
    kind: AddonKind,
    targets: Vec<PackTarget>,
    tags: Vec<&str>,
    signer: &Ed25519SigningKey,
) -> CatalogPackEntry {
    let bytes = format!("archive-{id}").into_bytes();
    let (sha256, sig) = signer.sign_package_bytes(&bytes);
    CatalogPackEntry {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        description: format!("Description for {name}"),
        author: author.into(),
        kind,
        targets,
        download_url: format!("{CATALOG_BASE_URL}/packs/{id}-1.0.0.irori-pack.zip"),
        sha256,
        package_signature: sig.to_base64(),
        package_key_id: None,
        permissions: None,
        size_bytes: 128 * 1024,
        seed: (kind == AddonKind::Pack).then(|| sample_seed("#ff6b2c")),
        preview_url: None,
        details: None,
        tags: tags.into_iter().map(str::to_owned).collect(),
        l10n: BTreeMap::new(),
    }
}

fn build_verified_catalog(
    packs: Vec<CatalogPackEntry>,
    revoked: Vec<RevocationEntry>,
) -> (VerifiedCatalog, AddonsTrustState, Ed25519SigningKey) {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let root = RootPayload {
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
            &cat_key.public_key(),
            BASE_NOW - 30 * DAY,
            BASE_NOW + 700 * DAY,
        )],
        threshold: 1,
    };
    let trust = AddonsTrustState::from_bootstrap_root(root).unwrap();
    let payload = CatalogPayload {
        seq: 12,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked,
        packs,
    };
    let env = CatalogEnvelope::sign(&payload, &cat_key).unwrap();
    let verified = verify_catalog_envelope(&trust, &env, BASE_NOW).unwrap();
    (verified, trust, cat_key)
}

#[test]
fn search_filter_sort_and_metrics_merge_work_deterministically() {
    let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
    let mut ember = make_entry(
        "community.ember-dusk",
        "Ember Dusk",
        "Aoi",
        AddonKind::Pack,
        vec![PackTarget::Desktop, PackTarget::Bigpicture],
        vec!["dark", "icons"],
        &signer,
    );
    ember.l10n.insert(
        "pt_BR".into(),
        LocalizedEntry {
            name: Some("Crepusculo Brasa".into()),
            description: Some("Tema escuro quente".into()),
        },
    );
    let clicks = make_entry(
        "community.deck-clicks",
        "Deck Clicks",
        "Mika",
        AddonKind::Pack,
        vec![PackTarget::Bigpicture],
        vec!["sounds", "glyphs"],
        &signer,
    );
    let hltb = make_entry(
        "community.hltb-badge",
        "Alpha HLTB",
        "Ken",
        AddonKind::Extension,
        vec![],
        vec!["metadata"],
        &signer,
    );
    let (verified, trust, _) =
        build_verified_catalog(vec![ember.clone(), clicks.clone(), hltb.clone()], vec![]);

    let metrics = parse_metrics_bytes(
        br#"{
            "generated_at": 1800000100,
            "packs": {
                "community.ember-dusk": { "downloads": 1200, "upvotes": 45 },
                "community.deck-clicks": { "downloads": 300, "upvotes": 190 }
            }
        }"#,
    )
    .unwrap();

    let mut state = CatalogState::default();
    state.apply_verified_catalog(&verified, Some(&metrics), &[]);
    assert_eq!(state.status, CatalogStatus::Ready);
    assert_eq!(state.catalog_seq, Some(12));
    assert_eq!(state.entries.len(), 3);
    assert!(verify_catalog_envelope(&trust, &verified.envelope, BASE_NOW).is_ok());

    let ids = |s: &CatalogState| -> Vec<String> {
        s.visible_entries()
            .into_iter()
            .map(|e| e.entry.id.clone())
            .collect()
    };
    assert_eq!(
        ids(&state),
        vec![
            "community.ember-dusk",
            "community.deck-clicks",
            "community.hltb-badge"
        ]
    );

    state.sort = CatalogSort::Downloads;
    assert_eq!(
        ids(&state),
        vec![
            "community.ember-dusk",
            "community.deck-clicks",
            "community.hltb-badge"
        ]
    );

    state.sort = CatalogSort::Upvotes;
    assert_eq!(
        ids(&state),
        vec![
            "community.deck-clicks",
            "community.ember-dusk",
            "community.hltb-badge"
        ]
    );

    state.sort = CatalogSort::Name;
    assert_eq!(
        ids(&state),
        vec![
            "community.hltb-badge",
            "community.deck-clicks",
            "community.ember-dusk"
        ]
    );

    state.sort = CatalogSort::Featured;
    for (filter, expected) in [
        (CatalogTargetFilter::Desktop, vec!["community.ember-dusk"]),
        (
            CatalogTargetFilter::BigPicture,
            vec!["community.ember-dusk", "community.deck-clicks"],
        ),
        (CatalogTargetFilter::Icons, vec!["community.ember-dusk"]),
        (CatalogTargetFilter::Glyphs, vec!["community.deck-clicks"]),
        (CatalogTargetFilter::Sounds, vec!["community.deck-clicks"]),
        (CatalogTargetFilter::Extension, vec!["community.hltb-badge"]),
    ] {
        state.target = filter;
        assert_eq!(ids(&state), expected, "filter={filter:?}");
        assert_eq!(state.count_for_filter(filter), expected.len());
    }

    state.target = CatalogTargetFilter::All;
    state.query = "mika".into();
    assert_eq!(ids(&state), vec!["community.deck-clicks"]);

    state.query = "crepusculo".into();
    let pt_hits: Vec<_> = state
        .visible_entries_for_locale("pt_BR")
        .into_iter()
        .map(|e| e.entry.id.as_str())
        .collect();
    assert_eq!(pt_hits, vec!["community.ember-dusk"]);

    let mut updated_metrics = MetricsSnapshot::default();
    updated_metrics.packs.insert(
        "community.hltb-badge".into(),
        PackMetrics {
            downloads: 9000,
            upvotes: 500,
        },
    );
    state.merge_metrics(&updated_metrics);
    assert_eq!(
        state.find_entry("community.hltb-badge").unwrap().metrics,
        PackMetrics {
            downloads: 9000,
            upvotes: 500
        }
    );
}

#[test]
fn maps_clock_skew_distinct_from_expired_snapshot_and_keeps_installed_usable() {
    let mut state = CatalogState::default();

    let skew_err = CatalogError::ClockSkew {
        now: BASE_NOW - 400,
        issued_at: BASE_NOW,
        skew_secs: 400,
    };
    state.record_catalog_error(&CatalogError::MissingTrustRoot);
    assert_eq!(state.status, CatalogStatus::MissingTrustRoot);
    assert!(state.status.installed_packs_usable());
    state.record_catalog_error(&skew_err);
    assert_eq!(state.status, CatalogStatus::ClockSkew { skew_secs: 400 });
    assert!(state.status.installed_packs_usable());
    assert!(!state.offline);

    let expired_err = CatalogError::ExpiredSnapshot {
        now: BASE_NOW + 7200,
        expires_at: BASE_NOW + 3600,
        expired_for_secs: 3600,
    };
    state.record_catalog_error(&expired_err);
    assert_eq!(
        state.status,
        CatalogStatus::ExpiredSnapshot {
            expired_for_secs: 3600
        }
    );
    assert!(state.status.installed_packs_usable());

    state.set_offline();
    assert!(state.offline);
    assert!(state.status.is_offline());
    assert!(state.status.installed_packs_usable());
}

#[test]
fn filters_advisory_and_critical_revocation_banners_and_blocks_critical_entries() {
    let signer = Ed25519SigningKey::generate_ephemeral().unwrap();
    let bad = make_entry(
        "community.bad-ext",
        "Bad Extension",
        "Mallory",
        AddonKind::Extension,
        vec![],
        vec![],
        &signer,
    );
    let glitch = make_entry(
        "community.glitch-pack",
        "Glitch Pack",
        "Dev",
        AddonKind::Pack,
        vec![PackTarget::Desktop],
        vec![],
        &signer,
    );
    let revocations = vec![
        RevocationEntry {
            id: "community.bad-ext".into(),
            versions: RevokedVersions::All,
            severity: RevocationSeverity::Critical,
            reason: "Token leak".into(),
        },
        RevocationEntry {
            id: "community.glitch-pack".into(),
            versions: RevokedVersions::List(vec!["1.0.0".into()]),
            severity: RevocationSeverity::Advisory,
            reason: "Contrast regression".into(),
        },
    ];
    let (verified, _, _) = build_verified_catalog(vec![bad.clone(), glitch.clone()], revocations);
    let installed = vec![
        InstalledAddonRef {
            id: "community.bad-ext".into(),
            version: "1.0.0".into(),
            kind: AddonKind::Extension,
        },
        InstalledAddonRef {
            id: "community.glitch-pack".into(),
            version: "1.0.0".into(),
            kind: AddonKind::Pack,
        },
    ];

    let mut state = CatalogState::default();
    state.apply_verified_catalog(&verified, None, &installed);

    assert_eq!(state.critical_revocations().len(), 1);
    assert_eq!(state.advisory_revocations().len(), 1);
    assert!(state.is_entry_critically_revoked(&bad));
    assert!(!state.is_entry_critically_revoked(&glitch));
    assert_eq!(
        state.entry_revocation(&glitch).map(|r| r.severity),
        Some(RevocationSeverity::Advisory)
    );

    state.dismiss_advisory("community.glitch-pack");
    state.dismiss_advisory("community.bad-ext");
    assert!(state.advisory_revocations().is_empty());
    assert_eq!(state.critical_revocations().len(), 1);
}

#[test]
fn trial_bar_state_transitions_none_peek_trial_compare_keep_and_discard() {
    let mut bar = TrialBarState::default();
    assert!(!bar.is_visible());
    assert!(!bar.can_compare());
    assert!(!bar.can_keep());
    assert!(!bar.can_discard());
    assert!(bar.to_snapshot().is_none());

    bar.enter_seed_peek("community.dusk".into(), "Ember Dusk".into(), "1.0.0".into());
    assert!(bar.is_visible());
    assert_eq!(bar.mode, TrialBarMode::SeedPeek);
    assert!(!bar.can_compare());
    assert!(!bar.can_keep());
    assert!(bar.can_discard());
    let snap = bar.to_snapshot().unwrap();
    assert!(snap.is_quick_peek);
    assert!(!snap.showing_original);

    bar.begin_starting_trial("community.dusk".into(), "Ember Dusk".into(), "1.0.0".into());
    assert!(bar.is_busy());
    assert!(!bar.can_discard());

    bar.enter_active_trial("community.dusk".into(), "Ember Dusk".into(), "1.0.0".into());
    assert_eq!(bar.mode, TrialBarMode::ActiveTrial);
    assert!(!bar.is_busy());
    assert!(bar.can_compare());
    assert!(bar.can_keep());
    assert!(bar.can_discard());
    assert!(!bar.is_showing_original());

    assert_eq!(bar.toggle_compare(), Some(TrialCompareView::Original));
    assert!(bar.is_showing_original());
    assert!(bar.to_snapshot().unwrap().showing_original);
    assert_eq!(bar.toggle_compare(), Some(TrialCompareView::Trial));
    assert!(!bar.is_showing_original());

    assert!(bar.begin_promoting());
    assert!(bar.is_promoting());
    assert!(bar.is_busy());
    assert_eq!(bar.toggle_compare(), None);
    assert!(!bar.begin_discarding());

    bar.fail_action("disk full".into());
    assert!(!bar.is_busy());
    assert_eq!(bar.error.as_deref(), Some("disk full"));

    assert!(bar.begin_promoting());
    bar.finish_promoted();
    assert!(!bar.is_visible());
    assert_eq!(bar.mode, TrialBarMode::None);

    let preview = PreviewMode::SeedPeek(Box::new(QuickPeekState {
        pack_id: "community.ocean".into(),
        pack_name: "Ocean Mist".into(),
        version: "2.0.0".into(),
        seed: sample_seed("#38bdf8"),
        rollback: TrialRollbackSnapshot::from_ui_prefs(&Default::default()),
    }));
    let mut from_preview = TrialBarState::from_preview_mode(&preview);
    assert_eq!(from_preview.mode, TrialBarMode::SeedPeek);
    assert!(from_preview.begin_discarding());
    assert!(from_preview.is_discarding());
    from_preview.finish_discarded();
    assert!(!from_preview.is_visible());
}

#[test]
fn trial_bar_snapshot_tracks_compare_view() {
    let snap = TrialBarSnapshot::from_compare_view(
        "community.dusk".into(),
        "Ember Dusk".into(),
        TrialCompareView::Original,
    );
    assert!(!snap.is_quick_peek);
    assert!(snap.showing_original);
}

#[test]
fn responsive_grid_columns_and_compact_count_behave_as_expected() {
    assert_eq!(catalog_grid_columns(30.0), 1);
    assert_eq!(catalog_grid_columns(55.0), 2);
    assert_eq!(catalog_grid_columns(90.0), 3);
    assert_eq!(catalog_grid_columns(125.0), 4);
    assert_eq!(catalog_grid_columns(160.0), 5);

    assert_eq!(compact_count(0), None);
    assert_eq!(compact_count(42), Some("42".into()));
    assert_eq!(compact_count(1_250), Some("1.2k".into()));
    assert_eq!(compact_count(105_000), Some("105k".into()));
    assert_eq!(compact_count(2_400_000), Some("2.4M".into()));
}
