//! Offline E2E integration tests covering the full Community Catalog /
//! Quick Peek / `TrialSession` / zero-I/O A/B compare / chained `A -> B -> discard` /
//! atomic `promote_trial` / crash-isolated `boot_sentinel` `active_trial` recovery
//! lifecycle and revocation enforcement.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::Paths;
use irori_extensions::{BootGuard, BootSentinel, ExtHostManager};
use irori_extensions_ui::state::catalog_state::{
    CatalogSort, CatalogState, CatalogStatus, TrialBarMode, TrialBarState,
};
use irori_packs::{
    AddonKind, AddonsTrustStore, CATALOG_BASE_URL, CatalogEnvelope, CatalogError, CatalogPackEntry,
    CatalogPayload, Ed25519SigningKey, InstalledAddonRef, PackTarget, PacksService, PreviewMode,
    RevocationEntry, RevocationSeverity, RevokedVersions, RootPayload, ThemeModePref, ThemeSeed,
    TrialCompareView, TrialRollbackSnapshot, TrustedKey, build_pack_archive, parse_metrics_bytes,
    uninstall_pack_dir, verify_catalog_envelope,
};
use irori_settings_schema::{
    AppSettings,
    settings::{PackSlotsPrefs, ThemePreference, UiPrefs},
};

const DAY: i64 = 24 * 60 * 60;
const BASE_NOW: i64 = 1_800_000_000;

fn seed_with_accent(accent: &str) -> ThemeSeed {
    ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: accent.into(),
        highlight: Some("#ff8e53".into()),
    }
}

fn build_signed_pack_entry(
    tmp_root: &Path,
    id: &str,
    name: &str,
    version: &str,
    accent: &str,
    signer: &Ed25519SigningKey,
) -> Result<(CatalogPackEntry, Vec<u8>)> {
    let src_dir = tmp_root.join("pack-src").join(id);
    std::fs::create_dir_all(&src_dir).context("create pack src dir")?;
    let manifest_json = format!(
        r##"{{
            "manifest_version": 2,
            "id": "{id}",
            "name": "{name}",
            "version": "{version}",
            "seed": {{
                "mode": "dark",
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "{accent}"
            }}
        }}"##
    );
    std::fs::write(src_dir.join("manifest.json"), manifest_json).context("write manifest.json")?;

    let zip_path = tmp_root.join("zips").join(format!("{id}-{version}.zip"));
    build_pack_archive(&src_dir, &zip_path).context("build pack zip archive")?;
    let bytes = std::fs::read(&zip_path).context("read built pack zip")?;
    let (sha256, sig) = signer.sign_package_bytes(&bytes);

    let entry = CatalogPackEntry {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        description: format!("Community pack {name}"),
        author: "community-tester".into(),
        kind: AddonKind::Pack,
        targets: vec![PackTarget::Desktop, PackTarget::Bigpicture],
        download_url: format!("{CATALOG_BASE_URL}/packs/{id}-{version}.irori-pack.zip"),
        sha256,
        package_signature: sig.to_base64(),
        package_key_id: None,
        permissions: None,
        size_bytes: bytes.len() as u64,
        seed: Some(seed_with_accent(accent)),
        preview_url: None,
        details: None,
        tags: vec!["dark".into()],
        l10n: BTreeMap::new(),
    };
    Ok((entry, bytes))
}

#[test]
fn catalog_metrics_quick_peek_chained_trial_promote_and_crash_recovery_e2e() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(&tmp.path().join("irori-home"));
    let svc = PacksService::with_cache_root(paths.data.join("packs"), paths.cache.clone());

    // 1. Ephemeral Ed25519 keypair + signed catalog + unsigned metrics.json merge.
    let root_key = Ed25519SigningKey::generate_ephemeral().expect("root key");
    let cat_key = Ed25519SigningKey::generate_ephemeral().expect("catalog key");
    let (entry_a, bytes_a) = build_signed_pack_entry(
        tmp.path(),
        "community.ember-dusk",
        "Ember Dusk",
        "1.0.0",
        "#ff6b2c",
        &cat_key,
    )
    .expect("build pack A");
    let (entry_b, bytes_b) = build_signed_pack_entry(
        tmp.path(),
        "community.nord-frost",
        "Nord Frost",
        "2.1.0",
        "#38bdf8",
        &cat_key,
    )
    .expect("build pack B");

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
    let state_dir = paths.data.join("state");
    let mut trust = AddonsTrustStore::from_state_dir(&state_dir, root).expect("trust store");
    let payload = CatalogPayload {
        seq: 7,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![],
        packs: vec![entry_a.clone(), entry_b.clone()],
    };
    let envelope = CatalogEnvelope::sign(&payload, &cat_key).expect("sign catalog");
    let verified = trust
        .verify_and_record_catalog(&envelope, BASE_NOW)
        .expect("verify signed catalog");

    let metrics = parse_metrics_bytes(
        br#"{
            "generated_at": 1800000010,
            "packs": {
                "community.ember-dusk": { "downloads": 1200, "upvotes": 95 },
                "community.nord-frost": { "downloads": 5400, "upvotes": 410 }
            }
        }"#,
    )
    .expect("parse unsigned metrics.json");

    let mut catalog_state = CatalogState::default();
    catalog_state.apply_verified_catalog(&verified, Some(&metrics), &[]);
    assert_eq!(catalog_state.status, CatalogStatus::Ready);
    assert_eq!(catalog_state.catalog_seq, Some(7));
    catalog_state.sort = CatalogSort::Downloads;
    let sorted = catalog_state.visible_entries();
    assert_eq!(sorted[0].entry.id, "community.nord-frost");
    assert_eq!(sorted[0].metrics.downloads, 5400);
    assert_eq!(sorted[1].entry.id, "community.ember-dusk");
    assert_eq!(sorted[1].metrics.upvotes, 95);
    assert!(verify_catalog_envelope(trust.state(), &verified.envelope, BASE_NOW).is_ok());

    // 2. Stage 0 Quick Peek directly from verified catalog seed (zero zip extraction).
    let mut user_ui = UiPrefs {
        theme_name: "Catppuccin Mocha".into(),
        theme: ThemePreference::Dark,
        big_picture_theme: "builtin:ember".into(),
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.pre-existing".into()),
            icon_pack: Some("community.orig-icons".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let pre_a = TrialRollbackSnapshot::from_ui_prefs(&user_ui);

    let peek = svc
        .start_quick_peek(&verified, "community.ember-dusk", pre_a.clone())
        .expect("start Stage 0 Quick Peek");
    assert_eq!(peek.seed.accent, "#ff6b2c");
    assert!(matches!(svc.preview_mode(), PreviewMode::SeedPeek(_)));
    assert!(!svc.trials_root().join("community.ember-dusk").exists());
    catalog_state.sync_trial_bar(TrialBarState::from_preview_mode(&svc.preview_mode()));
    assert_eq!(catalog_state.trial_bar.mode, TrialBarMode::SeedPeek);
    assert!(catalog_state.trial_bar.is_visible());
    assert!(!catalog_state.trial_bar.can_compare());
    assert!(!catalog_state.trial_bar.can_keep());
    assert!(catalog_state.trial_bar.can_discard());

    // 3. Stage 1 TrialSession (Pack A) + zero-I/O A/B compare.
    let trial_a = svc
        .start_trial(
            &trust,
            &verified,
            &entry_a,
            &bytes_a,
            BASE_NOW,
            TrialRollbackSnapshot::from_ui_prefs(&UiPrefs::default()),
        )
        .expect("start verified TrialSession A");
    assert_eq!(trial_a.rollback, pre_a);
    assert!(trial_a.trial_dir.join("manifest.json").is_file());
    catalog_state.sync_trial_bar(TrialBarState::from_preview_mode(&svc.preview_mode()));
    assert_eq!(catalog_state.trial_bar.mode, TrialBarMode::ActiveTrial);
    assert!(catalog_state.trial_bar.can_compare());
    assert!(catalog_state.trial_bar.can_keep());

    let mtime_before = std::fs::metadata(trial_a.trial_dir.join("manifest.json"))
        .expect("stat trial manifest")
        .modified()
        .expect("mtime before");
    assert_eq!(
        svc.toggle_trial_compare().expect("toggle to original"),
        TrialCompareView::Original
    );
    assert_eq!(
        catalog_state.trial_bar.toggle_compare(),
        Some(TrialCompareView::Original)
    );
    assert!(catalog_state.trial_bar.is_showing_original());
    assert_eq!(
        svc.toggle_trial_compare().expect("toggle back to trial"),
        TrialCompareView::Trial
    );
    assert_eq!(
        catalog_state.trial_bar.toggle_compare(),
        Some(TrialCompareView::Trial)
    );
    let mtime_after = std::fs::metadata(trial_a.trial_dir.join("manifest.json"))
        .expect("stat trial manifest")
        .modified()
        .expect("mtime after");
    assert_eq!(
        mtime_before, mtime_after,
        "A/B compare must do zero disk I/O"
    );

    // 4. Chained A -> B -> discard restores exact pre-A snapshot.
    let mid_a_snapshot = TrialRollbackSnapshot {
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.ember-dusk".into()),
            ..Default::default()
        },
        theme_name: "Transient Trial A".into(),
        theme: ThemePreference::Light,
        big_picture_theme: String::new(),
    };
    let trial_b = svc
        .start_trial(
            &trust,
            &verified,
            &entry_b,
            &bytes_b,
            BASE_NOW,
            mid_a_snapshot,
        )
        .expect("chain directly to TrialSession B");
    assert!(!trial_a.trial_dir.exists(), "trial A dir cleaned on switch");
    assert!(trial_b.trial_dir.is_dir());
    assert_eq!(
        trial_b.rollback, pre_a,
        "chained trial must keep pre-A state"
    );

    assert!(catalog_state.trial_bar.begin_discarding());
    let mut dirty_slots = PackSlotsPrefs {
        primary_pack: Some("community.nord-frost".into()),
        sound_pack: Some("community.nord-frost".into()),
        ..Default::default()
    };
    let restored = svc
        .discard_trial(Some(&mut dirty_slots))
        .expect("discard chained trial")
        .expect("restored snapshot");
    assert_eq!(restored, pre_a);
    assert!(!trial_b.trial_dir.exists());
    assert_eq!(dirty_slots.primary_pack, None);
    assert_eq!(dirty_slots.sound_pack, None);
    restored.apply_to_ui_prefs(&mut user_ui);
    assert_eq!(user_ui.theme_name, "Catppuccin Mocha");
    assert_eq!(
        user_ui.pack_slots.primary_pack.as_deref(),
        Some("community.pre-existing")
    );
    catalog_state.trial_bar.finish_discarded();
    assert!(!catalog_state.trial_bar.is_visible());

    // 5. Atomic promote_trial with zero second download.
    let trial_promote = svc
        .start_trial(&trust, &verified, &entry_a, &bytes_a, BASE_NOW, pre_a)
        .expect("start trial for promotion");
    let scaled_dir = trial_promote.trial_dir.join("scaled-sounds");
    std::fs::create_dir_all(&scaled_dir).expect("create transient scaled-sounds");
    std::fs::write(scaled_dir.join("nav.wav"), b"RIFF").expect("write transient wav");

    catalog_state.sync_trial_bar(TrialBarState::from_preview_mode(&svc.preview_mode()));
    assert!(catalog_state.trial_bar.begin_promoting());
    let installed = svc.promote_trial().expect("promote trial atomically");
    catalog_state.trial_bar.finish_promoted();
    assert!(!catalog_state.trial_bar.is_visible());
    assert_eq!(installed.manifest.id, "community.ember-dusk");
    assert_eq!(installed.dir, paths.data.join("packs/community.ember-dusk"));
    assert!(installed.dir.join("manifest.json").is_file());
    assert!(!installed.dir.join("scaled-sounds").exists());
    assert!(!trial_promote.trial_dir.exists());
    assert_eq!(svc.list_installed().len(), 1);

    // 6. Crash-isolated boot_sentinel.json active_trial recovery preserves installed packs & extensions.
    let mut app = AppSettings::default();
    app.ui.theme = ThemePreference::Dark;
    app.ui.theme_name = "Catppuccin Mocha".into();
    app.ui.pack_slots.primary_pack = Some("community.ember-dusk".into());
    app.enabled_extensions = vec!["community.hltb".into()];

    let ext_host = ExtHostManager::new();
    let guard = BootGuard::new(state_dir.clone());
    let _ = guard.begin_startup_prefs(false, &ext_host, app.ui.clone());
    assert!(guard.arm_first_window_for(&app, &ext_host).is_some());
    guard.clear_after_first_frame();
    assert!(!BootSentinel::sentinel_path(&state_dir).exists());

    // Start Trial B and arm active_trial inside boot_sentinel.json (never a separate file).
    let risky_trial = svc
        .start_trial(
            &trust,
            &verified,
            &entry_b,
            &bytes_b,
            BASE_NOW,
            TrialRollbackSnapshot::from_ui_prefs(&app.ui),
        )
        .expect("start risky trial B");
    guard
        .arm_trial(&risky_trial.pack_id)
        .expect("arm active_trial in boot_sentinel.json");
    assert!(BootSentinel::sentinel_path(&state_dir).is_file());
    assert!(!state_dir.join("active_trial.json").exists());

    // Simulated crash: boot fresh guard + ExtHostManager and verify only trial B is discarded.
    let next_ext_host = ExtHostManager::new();
    let next_guard = BootGuard::new(state_dir.clone());
    let effective_ui = next_guard.begin_startup_prefs(false, &next_ext_host, app.ui.clone());
    assert!(!next_guard.is_suppressed());
    assert!(!next_ext_host.is_suppressed());
    assert_eq!(
        next_guard.take_discarded_trial().as_deref(),
        Some("community.nord-frost")
    );
    assert_eq!(
        effective_ui.pack_slots.effective_desktop_pack(),
        Some("community.ember-dusk")
    );
    assert_eq!(effective_ui.theme_name, "Catppuccin Mocha");
    assert!(!BootSentinel::sentinel_path(&state_dir).exists());

    // Clean up crashed trial dir and verify installed pack remains intact.
    uninstall_pack_dir(svc.trials_root(), &risky_trial.trial_dir)
        .expect("cleanup crashed trial dir");
    assert!(!risky_trial.trial_dir.exists());
    let installed_after = svc.list_installed();
    assert_eq!(installed_after.len(), 1);
    assert_eq!(installed_after[0].manifest.id, "community.ember-dusk");
}

#[test]
fn revocations_clock_skew_and_expired_snapshot_enforce_safety_e2e() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(&tmp.path().join("irori-home"));
    let svc = PacksService::with_cache_root(paths.data.join("packs"), paths.cache.clone());
    let state_dir = paths.data.join("state");

    let root_key = Ed25519SigningKey::generate_ephemeral().expect("root key");
    let cat_key = Ed25519SigningKey::generate_ephemeral().expect("cat key");
    let (revoked_entry, revoked_bytes) = build_signed_pack_entry(
        tmp.path(),
        "community.bad-pack",
        "Bad Pack",
        "1.0.0",
        "#ef4444",
        &cat_key,
    )
    .expect("build revoked pack");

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
    let mut trust = AddonsTrustStore::from_state_dir(&state_dir, root).expect("trust store");
    let payload = CatalogPayload {
        seq: 10,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![RevocationEntry {
            id: "community.bad-pack".into(),
            versions: RevokedVersions::All,
            severity: RevocationSeverity::Critical,
            reason: "Compromised bundle".into(),
        }],
        packs: vec![revoked_entry.clone()],
    };
    let envelope = CatalogEnvelope::sign(&payload, &cat_key).expect("sign catalog");

    // Clock skew vs expired snapshot map distinctly while keeping installed packs usable.
    let mut state = CatalogState::default();
    let skew_err = verify_catalog_envelope(trust.state(), &envelope, BASE_NOW - 600)
        .expect_err("clock skew rejected");
    assert!(matches!(skew_err, CatalogError::ClockSkew { .. }));
    state.record_catalog_error(&skew_err);
    assert!(matches!(state.status, CatalogStatus::ClockSkew { .. }));
    assert!(state.status.installed_packs_usable());

    let expired_err = verify_catalog_envelope(trust.state(), &envelope, BASE_NOW + 7200)
        .expect_err("expired snapshot rejected");
    assert!(matches!(expired_err, CatalogError::ExpiredSnapshot { .. }));
    state.record_catalog_error(&expired_err);
    assert!(matches!(
        state.status,
        CatalogStatus::ExpiredSnapshot { .. }
    ));
    assert!(state.status.installed_packs_usable());

    // Valid window verifies catalog, surfaces critical revocation, and blocks peek + trial.
    let verified = trust
        .verify_and_record_catalog(&envelope, BASE_NOW)
        .expect("verify catalog");
    let installed = vec![InstalledAddonRef {
        id: "community.bad-pack".into(),
        version: "1.0.0".into(),
        kind: AddonKind::Pack,
    }];
    state.apply_verified_catalog(&verified, None, &installed);
    assert_eq!(state.critical_revocations().len(), 1);
    assert!(state.is_entry_critically_revoked(&revoked_entry));

    let snap = TrialRollbackSnapshot::from_ui_prefs(&UiPrefs::default());
    assert!(
        svc.start_quick_peek(&verified, "community.bad-pack", snap.clone())
            .is_err(),
        "critically revoked entry must block Quick Peek"
    );
    assert!(
        svc.start_trial(
            &trust,
            &verified,
            &revoked_entry,
            &revoked_bytes,
            BASE_NOW,
            snap
        )
        .is_err(),
        "critically revoked entry must block TrialSession"
    );
}
