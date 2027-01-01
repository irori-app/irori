use crate::{TrialSession, ValidationProfile, validate_pack_dir};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use irori_settings_schema::settings::{PackSlotsPrefs, ThemePreference, UiPrefs};

use crate::PacksService;
use crate::catalog::{
    AddonKind, AddonsTrustStore, CATALOG_BASE_URL, CatalogEnvelope, CatalogPackEntry,
    CatalogPayload, RevocationEntry, RevocationSeverity, RevokedVersions, RootPayload, TrustedKey,
};
use crate::crypto::Ed25519SigningKey;
use crate::manifest::{PackTarget, ThemeModePref, ThemeSeed};
use crate::trial::{
    ICON_ATLAS_EVICT_PREFIX, PackTeardownHooks, PreviewMode, TeardownStep, TeardownTarget,
    TrialCompareView, TrialRollbackSnapshot, clear_orphaned_pack_refs,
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
        highlight: None,
    }
}

fn build_pack_zip_bytes(id: &str, version: &str, accent: &str) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        let manifest = format!(
            r##"{{
                "manifest_version": 2,
                "id": "{id}",
                "name": "Pack {id}",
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
        zip.write_all(manifest.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    buf.into_inner()
}

fn signed_entry(
    id: &str,
    version: &str,
    accent: &str,
    signer: &Ed25519SigningKey,
) -> (CatalogPackEntry, Vec<u8>) {
    let bytes = build_pack_zip_bytes(id, version, accent);
    let (sha256, sig) = signer.sign_package_bytes(&bytes);
    let entry = CatalogPackEntry {
        id: id.into(),
        name: format!("Pack {id}"),
        version: version.into(),
        description: "Test pack".into(),
        author: "tester".into(),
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
        tags: vec![],
        l10n: BTreeMap::new(),
    };
    (entry, bytes)
}

fn sample_original_snapshot() -> TrialRollbackSnapshot {
    TrialRollbackSnapshot {
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.original".into()),
            icon_pack: Some("community.orig-icons".into()),
            ..Default::default()
        },
        theme_name: "Catppuccin Mocha".into(),
        theme: ThemePreference::Dark,
        big_picture_theme: "builtin:ember".into(),
    }
}

#[test]
fn mutually_exclusive_preview_modes_transition_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let svc = PacksService::with_cache_root(tmp.path().join("packs"), tmp.path().join("cache"));

    // Create a local dev pack dir.
    let dev_dir = tmp.path().join("my-dev-pack");
    std::fs::create_dir_all(&dev_dir).unwrap();
    std::fs::write(
        dev_dir.join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "name": "Dev Draft",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .unwrap();

    // Build signed catalog with pack A.
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (entry_a, bytes_a) = signed_entry("community.alpha", "1.0.0", "#ff6b2c", &cat_key);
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
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state"), root).unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![],
        packs: vec![entry_a.clone()],
    };
    let catalog = trust
        .verify_and_record_catalog(
            &CatalogEnvelope::sign(&payload, &cat_key).unwrap(),
            BASE_NOW,
        )
        .unwrap();

    let orig = sample_original_snapshot();

    // 1. Start dev_watch.
    let dev = svc.start_dev_watch(&dev_dir).unwrap();
    assert_eq!(dev.pack_id, "local.my-dev-pack");
    assert!(matches!(svc.preview_mode(), PreviewMode::DevWatch(_)));

    // 2. Starting Quick Peek (`seed_peek`) cleanly clears dev_watch without downloading zip.
    let peek = svc
        .start_quick_peek(&catalog, "community.alpha", orig.clone())
        .unwrap();
    assert_eq!(peek.pack_id, "community.alpha");
    assert_eq!(peek.seed.accent, "#ff6b2c");
    assert!(matches!(svc.preview_mode(), PreviewMode::SeedPeek(_)));
    assert!(!svc.trials_root().join("community.alpha").exists());

    // A synchronous cancel must not interrupt a concurrently prepared replacement.
    {
        let _operation = svc.preview_writer().unwrap();
        assert!(svc.stop_quick_peek().is_none());
    }
    assert_eq!(svc.stop_quick_peek(), Some(orig.clone()));
    assert!(svc.stop_quick_peek().is_none());
    svc.start_quick_peek(&catalog, "community.alpha", orig.clone())
        .unwrap();

    // 3. Starting TrialSession cleanly replaces seed_peek and preserves original snapshot.
    let trial = svc
        .start_trial(
            &trust,
            &catalog,
            &entry_a,
            &bytes_a,
            BASE_NOW,
            TrialRollbackSnapshot::from_ui_prefs(&UiPrefs::default()),
        )
        .unwrap();
    assert_eq!(trial.rollback, orig);
    assert!(trial.trial_dir.is_dir());
    assert!(matches!(svc.preview_mode(), PreviewMode::ActiveTrial(_)));

    // 4. Switching back to dev_watch tears down and deletes the trial dir.
    svc.start_dev_watch(&dev_dir).unwrap();
    assert!(matches!(svc.preview_mode(), PreviewMode::DevWatch(_)));
    assert!(!trial.trial_dir.exists());

    // 5. Stopping dev_watch returns to None.
    assert!(svc.stop_dev_watch());
    assert_eq!(svc.preview_mode(), PreviewMode::None);
}

#[test]
fn trial_verifies_ed25519_sha256_and_revocation_before_extraction() {
    let tmp = tempfile::tempdir().unwrap();
    let svc = PacksService::with_cache_root(tmp.path().join("packs"), tmp.path().join("cache"));

    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let wrong_key = Ed25519SigningKey::generate_ephemeral().unwrap();

    let (good_entry, good_bytes) = signed_entry("community.good", "1.0.0", "#ff6b2c", &cat_key);
    let (bad_sig_entry, bad_sig_bytes) =
        signed_entry("community.badsig", "1.0.0", "#38bdf8", &wrong_key);
    let (revoked_entry, revoked_bytes) =
        signed_entry("community.revoked", "1.0.0", "#ef4444", &cat_key);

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
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state"), root).unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![RevocationEntry {
            id: "community.revoked".into(),
            versions: RevokedVersions::All,
            severity: RevocationSeverity::Critical,
            reason: "Malicious payload".into(),
        }],
        packs: vec![
            good_entry.clone(),
            bad_sig_entry.clone(),
            revoked_entry.clone(),
        ],
    };
    let catalog = trust
        .verify_and_record_catalog(
            &CatalogEnvelope::sign(&payload, &cat_key).unwrap(),
            BASE_NOW,
        )
        .unwrap();

    let snap = sample_original_snapshot();

    // Tampered bytes (SHA-256 mismatch) rejected BEFORE extraction.
    let mut tampered = good_bytes.clone();
    tampered.push(0x00);
    assert!(
        svc.start_trial(
            &trust,
            &catalog,
            &good_entry,
            &tampered,
            BASE_NOW,
            snap.clone()
        )
        .is_err()
    );
    assert!(!svc.trials_root().join("community.good").exists());

    // Wrong Ed25519 signature rejected BEFORE extraction.
    assert!(
        svc.start_trial(
            &trust,
            &catalog,
            &bad_sig_entry,
            &bad_sig_bytes,
            BASE_NOW,
            snap.clone()
        )
        .is_err()
    );
    assert!(!svc.trials_root().join("community.badsig").exists());

    // Critically revoked pack rejected BEFORE extraction.
    let rev_err = svc
        .start_trial(
            &trust,
            &catalog,
            &revoked_entry,
            &revoked_bytes,
            BASE_NOW,
            snap.clone(),
        )
        .unwrap_err();
    assert!(format!("{rev_err:#}").contains("revoked"));
    assert!(!svc.trials_root().join("community.revoked").exists());

    // Valid pack extracts into `<cache>/pack-trials/<id>/`.
    let session = svc
        .start_trial(&trust, &catalog, &good_entry, &good_bytes, BASE_NOW, snap)
        .unwrap();
    assert_eq!(
        session.trial_dir,
        tmp.path().join("cache/pack-trials/community.good")
    );
    assert!(session.trial_dir.join("manifest.json").is_file());
}

#[test]
fn chained_trials_preserve_original_rollback_and_toggle_compare_without_disk_io() {
    let tmp = tempfile::tempdir().unwrap();
    let svc = PacksService::with_cache_root(tmp.path().join("packs"), tmp.path().join("cache"));

    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (entry_a, bytes_a) = signed_entry("community.trial-a", "1.0.0", "#ff6b2c", &cat_key);
    let (entry_b, bytes_b) = signed_entry("community.trial-b", "2.0.0", "#22c55e", &cat_key);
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
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state2"), root).unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![],
        packs: vec![entry_a.clone(), entry_b.clone()],
    };
    let catalog = trust
        .verify_and_record_catalog(
            &CatalogEnvelope::sign(&payload, &cat_key).unwrap(),
            BASE_NOW,
        )
        .unwrap();

    let pre_a = sample_original_snapshot();

    // Trial A starts from pre-A state.
    let trial_a = svc
        .start_trial(
            &trust,
            &catalog,
            &entry_a,
            &bytes_a,
            BASE_NOW,
            pre_a.clone(),
        )
        .unwrap();
    assert_eq!(trial_a.rollback, pre_a);
    assert!(trial_a.trial_dir.is_dir());

    // Chain directly to Trial B (passing a mutated "current" snapshot that MUST be ignored).
    let mid_a_state = TrialRollbackSnapshot {
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.trial-a".into()),
            ..Default::default()
        },
        theme_name: "Wrong Mid State".into(),
        theme: ThemePreference::Light,
        big_picture_theme: String::new(),
    };
    let trial_b = svc
        .start_trial(&trust, &catalog, &entry_b, &bytes_b, BASE_NOW, mid_a_state)
        .unwrap();
    assert_eq!(
        trial_b.rollback, pre_a,
        "chained trial A -> B must preserve original pre-A snapshot"
    );
    assert!(!trial_a.trial_dir.exists(), "trial A dir cleaned on switch");
    assert!(trial_b.trial_dir.is_dir());

    // Zero-I/O A/B compare: even if we verify mtime / do not touch disk, toggling works purely in memory.
    let mtime_before = std::fs::metadata(trial_b.trial_dir.join("manifest.json"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        svc.toggle_trial_compare().unwrap(),
        TrialCompareView::Original
    );
    assert!(svc.active_trial().unwrap().is_showing_original());
    assert_eq!(svc.toggle_trial_compare().unwrap(), TrialCompareView::Trial);
    assert!(!svc.active_trial().unwrap().is_showing_original());
    let mtime_after = std::fs::metadata(trial_b.trial_dir.join("manifest.json"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(mtime_before, mtime_after);

    // Discarding B restores the ORIGINAL pre-A user state and removes trial B dir.
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.trial-b".into()),
        ..Default::default()
    };
    let restored = svc.discard_trial(Some(&mut slots)).unwrap().unwrap();
    assert_eq!(restored, pre_a);
    assert!(!trial_b.trial_dir.exists());
    assert_eq!(svc.preview_mode(), PreviewMode::None);
    // Applying restored snapshot recovers pre-A UiPrefs completely.
    let mut ui_prefs = UiPrefs::default();
    restored.apply_to_ui_prefs(&mut ui_prefs);
    assert_eq!(ui_prefs.pack_slots, pre_a.pack_slots);
    assert_eq!(ui_prefs.theme_name, "Catppuccin Mocha");
}

fn ready_to_keep() -> (tempfile::TempDir, PacksService, TrialSession) {
    let tmp = tempfile::tempdir().unwrap();
    let svc = PacksService::with_cache_root(tmp.path().join("packs"), tmp.path().join("cache"));

    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (entry, bytes) = signed_entry("community.promote-me", "1.2.3", "#a855f7", &cat_key);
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
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state"), root).unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![],
        packs: vec![entry.clone()],
    };
    let catalog = trust
        .verify_and_record_catalog(
            &CatalogEnvelope::sign(&payload, &cat_key).unwrap(),
            BASE_NOW,
        )
        .unwrap();

    let session = svc
        .start_trial(
            &trust,
            &catalog,
            &entry,
            &bytes,
            BASE_NOW,
            sample_original_snapshot(),
        )
        .unwrap();
    (tmp, svc, session)
}

#[test]
fn keep_never_removes_an_unrelated_installed_directory() {
    let (tmp, svc, session) = ready_to_keep();
    let local = tmp.path().join("packs").join(&session.pack_id);
    std::fs::create_dir_all(&local).unwrap();
    std::fs::write(local.join("unrelated.txt"), "local pack").unwrap();
    let rev = svc.inventory_revision();
    assert!(svc.promote_trial().is_err());
    assert_eq!(
        std::fs::read_to_string(local.join("unrelated.txt")).unwrap(),
        "local pack"
    );
    assert_eq!(svc.inventory_revision(), rev);
    assert!(session.trial_dir.is_dir());
    assert!(svc.active_trial().is_some());
}

#[test]
fn keep_rejects_a_changed_but_still_valid_trial() {
    let (_tmp, svc, session) = ready_to_keep();
    let file = session.trial_dir.join("manifest.json");
    let manifest = std::fs::read_to_string(&file).unwrap();
    let changed = manifest.replace("Pack ", "Test ");
    assert_ne!(changed, manifest);
    assert_eq!(changed.len(), manifest.len());
    std::fs::write(file, changed).unwrap();
    assert!(
        validate_pack_dir(&session.trial_dir, ValidationProfile::HubStrict)
            .into_result()
            .is_ok()
    );
    assert!(svc.promote_trial().is_err());
    assert!(svc.list_installed().is_empty());
    assert!(session.trial_dir.is_dir());
}

#[test]
fn keep_checks_staging_and_rejects_unexpected_entries() {
    let (tmp, svc, session) = ready_to_keep();
    let dest = tmp.path().join("staging");
    std::fs::create_dir(&dest).unwrap();
    session.contents.copy_to(&session.trial_dir, &dest).unwrap();
    assert_eq!(
        std::fs::read(dest.join("manifest.json")).unwrap(),
        std::fs::read(session.trial_dir.join("manifest.json")).unwrap()
    );
    std::fs::write(session.trial_dir.join(".extra"), "unexpected").unwrap();
    assert!(svc.promote_trial().is_err());
    assert_eq!(svc.inventory_revision(), 0);
    assert!(svc.list_installed().is_empty());
}

#[test]
fn promote_trial_moves_atomically_with_zero_second_download_and_strips_scaled_sounds() {
    let (tmp, svc, session) = ready_to_keep();
    use crate::composition::{PackComposition, PackSlotKind};
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.original".into()),
        icon_pack: Some("community.icons".into()),
        sound_pack: Some("community.sound".into()),
        ..Default::default()
    };
    let preview = PackComposition::active(&svc, &slots);
    assert_eq!(preview.id(PackSlotKind::Icon), Some("community.icons"));
    assert_eq!(preview.id(PackSlotKind::Sound), Some("community.sound"));
    let temporary = preview.get(PackSlotKind::BigPicture).unwrap();
    assert_eq!(temporary.dir, session.trial_dir);
    assert!(temporary.is_dev);
    let ids = PackSlotKind::ALL.map(|slot| preview.id(slot).map(str::to_owned));
    assert_eq!(
        svc.toggle_trial_compare().unwrap(),
        TrialCompareView::Original
    );
    assert_eq!(
        PackComposition::active(&svc, &slots).id(PackSlotKind::BigPicture),
        Some("community.original")
    );
    // Keep while looking at Original still installs the candidate.
    // Simulate scaled sound cache written into the trial dir during preview.
    let scaled = session.trial_dir.join("scaled-sounds");
    std::fs::create_dir_all(&scaled).unwrap();
    std::fs::write(scaled.join("move.wav"), b"RIFF").unwrap();

    // Promote directly from disk without any second download.
    let installed = svc.promote_trial().unwrap();
    slots.primary_pack = Some(installed.manifest.id.clone());
    let kept = PackComposition::saved(&svc, &slots);
    assert_eq!(
        ids,
        PackSlotKind::ALL.map(|slot| kept.id(slot).map(str::to_owned))
    );
    let durable = kept.get(PackSlotKind::BigPicture).unwrap();
    assert_eq!(temporary.manifest, durable.manifest);
    assert_eq!(durable.dir, installed.dir);
    assert!(!durable.is_dev);
    assert_eq!(installed.manifest.id, "community.promote-me");
    assert_eq!(installed.dir, tmp.path().join("packs/community.promote-me"));
    assert!(installed.dir.join("manifest.json").is_file());
    assert!(!installed.dir.join("scaled-sounds").exists());
    assert!(!session.trial_dir.exists());
    assert_eq!(svc.preview_mode(), PreviewMode::None);
    assert_eq!(svc.list_installed().len(), 1);
}

#[test]
fn teardown_runs_before_fs_mutation_on_discard_promote_and_uninstall_and_cleans_orphaned_slots() {
    let tmp = tempfile::tempdir().unwrap();
    let svc = PacksService::with_cache_root(tmp.path().join("packs"), tmp.path().join("cache"));

    let log: Arc<Mutex<Vec<(TeardownStep, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let evicted_prefixes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let mk = |step: TeardownStep, log: Arc<Mutex<Vec<(TeardownStep, bool)>>>| {
        Some(Arc::new(move |target: &TeardownTarget| {
            // Assert target directory STILL EXISTS when teardown executes!
            let exists_during_teardown = target.dir().exists();
            log.lock().unwrap().push((step, exists_during_teardown));
        }) as Arc<dyn Fn(&TeardownTarget) + Send + Sync>)
    };
    let evict_log = Arc::clone(&evicted_prefixes);
    let log_evict_step = Arc::clone(&log);
    svc.set_teardown_hooks(PackTeardownHooks {
        stop_pack_ambient_immediate: mk(TeardownStep::StopPackAmbientImmediate, Arc::clone(&log)),
        stop_nav_sound_immediate: mk(TeardownStep::StopNavSoundImmediate, Arc::clone(&log)),
        stop_backdrop_immediate: mk(TeardownStep::StopBackdropImmediate, Arc::clone(&log)),
        invalidate_sound_caches: mk(TeardownStep::InvalidateSoundCaches, Arc::clone(&log)),
        evict_atlas_prefix: Some(Arc::new(move |prefix: &str| {
            evict_log.lock().unwrap().push(prefix.to_string());
            log_evict_step
                .lock()
                .unwrap()
                .push((TeardownStep::EvictAtlasPrefix, true));
        })),
    });

    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (entry, bytes) = signed_entry("community.ordered", "1.0.0", "#f59e0b", &cat_key);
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
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state"), root).unwrap();
    let payload = CatalogPayload {
        seq: 1,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![],
        packs: vec![entry.clone()],
    };
    let catalog = trust
        .verify_and_record_catalog(
            &CatalogEnvelope::sign(&payload, &cat_key).unwrap(),
            BASE_NOW,
        )
        .unwrap();

    let expected_order = vec![
        (TeardownStep::StopPackAmbientImmediate, true),
        (TeardownStep::StopNavSoundImmediate, true),
        (TeardownStep::StopBackdropImmediate, true),
        (TeardownStep::InvalidateSoundCaches, true),
        (TeardownStep::EvictAtlasPrefix, true),
    ];

    // 1. Discard trial: teardown runs BEFORE directory removal & cleans orphaned PackSlotsPrefs.
    let session = svc
        .start_trial(
            &trust,
            &catalog,
            &entry,
            &bytes,
            BASE_NOW,
            sample_original_snapshot(),
        )
        .unwrap();
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.ordered".into()),
        sound_pack: Some("community.ordered".into()),
        icon_pack: Some("community.keep-me".into()),
        ..Default::default()
    };
    svc.discard_trial(Some(&mut slots)).unwrap();
    assert!(!session.trial_dir.exists());
    assert_eq!(*log.lock().unwrap(), expected_order);
    assert_eq!(slots.primary_pack, None);
    assert_eq!(slots.sound_pack, None);
    assert_eq!(slots.icon_pack.as_deref(), Some("community.keep-me"));

    // 2. Promote trial: teardown runs BEFORE atomic rename.
    log.lock().unwrap().clear();
    let session2 = svc
        .start_trial(
            &trust,
            &catalog,
            &entry,
            &bytes,
            BASE_NOW,
            sample_original_snapshot(),
        )
        .unwrap();
    let installed = svc.promote_trial().unwrap();
    assert!(!session2.trial_dir.exists());
    assert!(installed.dir.is_dir());
    assert_eq!(*log.lock().unwrap(), expected_order);

    // 3. Uninstall pack: teardown runs BEFORE directory removal & scrubs every orphaned slot.
    log.lock().unwrap().clear();
    let mut slots2 = PackSlotsPrefs {
        primary_pack: Some("community.ordered".into()),
        desktop_pack: Some("community.ordered".into()),
        bigpicture_pack: Some("community.ordered".into()),
        icon_pack: Some("community.ordered".into()),
        glyph_pack: Some("community.ordered".into()),
        sound_pack: Some("community.other".into()),
        ..Default::default()
    };
    svc.uninstall_cleaning_slots("community.ordered", Some(&mut slots2))
        .unwrap();
    assert!(!installed.dir.exists());
    assert_eq!(*log.lock().unwrap(), expected_order);
    assert_eq!(slots2.primary_pack, None);
    assert_eq!(slots2.desktop_pack, None);
    assert_eq!(slots2.bigpicture_pack, None);
    assert_eq!(slots2.icon_pack, None);
    assert_eq!(slots2.glyph_pack, None);
    assert_eq!(slots2.sound_pack.as_deref(), Some("community.other"));

    let prefixes = evicted_prefixes.lock().unwrap();
    assert_eq!(prefixes.len(), 3);
    assert!(prefixes.iter().all(|p| p == ICON_ATLAS_EVICT_PREFIX));
    assert!(!clear_orphaned_pack_refs(&mut slots2, "community.ordered"));
}

mod keep_tests;
