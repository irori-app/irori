use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_packs::{
    AddonKind, AddonsTrustState, CATALOG_BASE_URL, CatalogEnvelope, CatalogPackEntry,
    CatalogPayload, Ed25519SigningKey, InstalledAddonRef, PackTarget, RevocationEntry,
    RevocationSeverity, RevokedVersions, RootPayload, ThemeModePref, ThemeSeed, TrustedKey,
    verify_catalog_envelope,
};
use irori_services::Backend;

use super::*;
use crate::state::catalog_state::TrialBarMode;

const DAY: i64 = 24 * 60 * 60;
const BASE_NOW: i64 = 1_800_000_000;

pub(crate) fn ensure_catalog_test_paths() -> &'static std::path::Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp catalog test dir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });
    dir.path()
}

#[gpui_kit::test]
fn catalogue_help_changes_topics_offline_and_copies_one_command(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|_| {
                CatalogBrowserView::new(CatalogState::default())
                    .with_verified_catalog(signed_catalog())
            });
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("open catalog test window")
    });
    let mut view = VisualTestContext::from_window(handle, cx);
    view.update(|w, cx| crate::help::show_guide(crate::help::Topic::Trust, w, cx));
    for id in ["guide-go-badge", "guide-copy-0"] {
        view.run_until_parked();
        view.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let center = view
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        view.simulate_click(center, Modifiers::default());
    }
    view.run_until_parked();
    assert_eq!(
        view.read(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some("irori ext new community.lantern --kind ui-slot")
    );
    view.update(|w, cx| w.close_dialog(cx));
    view.run_until_parked();
    assert!(!view.update(|w, cx| w.has_active_dialog(cx)));
}

fn sample_seed() -> ThemeSeed {
    ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: "#ff6b2c".into(),
        highlight: None,
    }
}

pub(super) fn signed_catalog() -> Arc<VerifiedCatalog> {
    let (root, env) = signed_fixture(b"pack-zip", 64 * 1024);
    let trust = AddonsTrustState::from_bootstrap_root(root).unwrap();
    Arc::new(verify_catalog_envelope(&trust, &env, BASE_NOW).unwrap())
}

fn signed_fixture(bytes: &[u8], size: u64) -> (RootPayload, CatalogEnvelope) {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (sha_pack, sig_pack) = cat_key.sign_package_bytes(bytes);
    let (sha_ext, sig_ext) = cat_key.sign_package_bytes(b"ext-zip");
    let (sha_rev, sig_rev) = cat_key.sign_package_bytes(b"rev-zip");

    let packs = vec![
        CatalogPackEntry {
            id: "community.ember-dusk".into(),
            name: "Ember Dusk".into(),
            version: "1.0.0".into(),
            description: "Warm sunset palette".into(),
            author: "Aoi".into(),
            kind: AddonKind::Pack,
            targets: vec![PackTarget::Desktop, PackTarget::Bigpicture],
            download_url: format!("{CATALOG_BASE_URL}/packs/ember-1.0.0.irori-pack.zip"),
            sha256: sha_pack,
            package_signature: sig_pack.to_base64(),
            package_key_id: None,
            permissions: None,
            size_bytes: size,
            seed: Some(sample_seed()),
            preview_url: None,
            details: None,
            tags: vec!["icons".into()],
            l10n: BTreeMap::new(),
        },
        CatalogPackEntry {
            id: "community.hltb".into(),
            name: "HLTB Companion".into(),
            version: "2.1.0".into(),
            description: "Completion time badges".into(),
            author: "Ken".into(),
            kind: AddonKind::Extension,
            targets: vec![],
            download_url: format!("{CATALOG_BASE_URL}/ext/hltb-2.1.0.zip"),
            sha256: sha_ext,
            package_signature: sig_ext.to_base64(),
            package_key_id: None,
            permissions: None,
            size_bytes: 24 * 1024,
            seed: None,
            preview_url: None,
            details: Some(irori_packs::catalog::types::ReleaseDetails {
                license: "MIT".into(),
                changes: "Adds compact badges for small screens.".into(),
                compatibility: "Irori 1.6.8 · API 1".into(),
                permission_purpose: "Reads game titles to match completion times.".into(),
                dependencies: vec!["Community time service".into()],
            }),
            tags: vec![],
            l10n: BTreeMap::new(),
        },
        CatalogPackEntry {
            id: "community.revoked-pack".into(),
            name: "Revoked Pack".into(),
            version: "1.0.0".into(),
            description: "Should be blocked".into(),
            author: "Bad".into(),
            kind: AddonKind::Pack,
            targets: vec![PackTarget::Desktop],
            download_url: format!("{CATALOG_BASE_URL}/packs/revoked-1.0.0.irori-pack.zip"),
            sha256: sha_rev,
            package_signature: sig_rev.to_base64(),
            package_key_id: None,
            permissions: None,
            size_bytes: 16 * 1024,
            seed: Some(sample_seed()),
            preview_url: None,
            details: None,
            tags: vec![],
            l10n: BTreeMap::new(),
        },
    ];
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
    let payload = CatalogPayload {
        seq: 7,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: vec![RevocationEntry {
            id: "community.revoked-pack".into(),
            versions: RevokedVersions::All,
            severity: RevocationSeverity::Critical,
            reason: "Malicious payload".into(),
        }],
        packs,
    };
    (root, CatalogEnvelope::sign(&payload, &cat_key).unwrap())
}

#[gpui_kit::test]
fn switching_an_archive_to_a_palette_retires_files_off_the_window_thread(cx: &mut TestAppContext) {
    use irori_packs::{AddonsTrustStore, PacksService, TrialRollbackSnapshot};
    use std::io::Write;
    use std::sync::Mutex;
    use std::thread;

    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let packs = PacksService::new(tmp.path().join("packs"));
    let id = "community.ember-dusk";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    let manifest = serde_json::json!({
        "manifest_version":2,"id":id,"name":"Ember Dusk","version":"1.0.0",
        "seed":sample_seed(), "targets":["desktop","bigpicture"]
    });
    zip.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let (root, env) = signed_fixture(&bytes, bytes.len() as u64);
    let mut trust = AddonsTrustStore::from_state_dir(&tmp.path().join("state"), root).unwrap();
    let catalog = Arc::new(trust.verify_and_record_catalog(&env, BASE_NOW).unwrap());
    let entry = catalog.payload.find_pack(id).unwrap();
    let rollback = TrialRollbackSnapshot::from_ui_prefs(&Default::default());
    let trial = packs
        .start_trial(&trust, &catalog, entry, &bytes, BASE_NOW, rollback.clone())
        .unwrap();
    let window_thread = thread::current().id();
    let cleared = Arc::new(Mutex::new(None));
    let marker = cleared.clone();
    let callbacks = PackApplyCallbacks {
        clear_trial_sentinel: Some(Arc::new(move || {
            *marker.lock().unwrap() = Some(thread::current().id());
        })),
        ..Default::default()
    };
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        let rt = crate::trial_bar::ensure_runtime(cx);
        rt.packs = packs.clone();
        rt.state
            .enter_active_trial(id.into(), entry.name.clone(), entry.version.clone());
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            let state = crate::trial_bar::current_trial_state(cx);
            cx.new(|_| {
                crate::trial_bar::TrialBarView::from_state(state, PackApplyCallbacks::default())
            })
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        let revoked = crate::trial_bar::trigger_quick_peek(
            &catalog,
            "community.revoked-pack",
            &callbacks,
            w,
            cx,
        );
        assert!(revoked.is_err());
        assert!(trial.trial_dir.is_dir());
        crate::trial_bar::trigger_quick_peek(&catalog, id, &callbacks, w, cx).unwrap();
    });
    for _ in 0..500 {
        vcx.run_until_parked();
        if vcx.read(|cx| crate::trial_bar::current_trial_state(cx).mode == TrialBarMode::SeedPeek) {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        vcx.read(|cx| crate::trial_bar::current_trial_state(cx).mode),
        TrialBarMode::SeedPeek
    );
    assert!(!trial.trial_dir.exists());
    assert_ne!(cleared.lock().unwrap().unwrap(), window_thread);
    assert_eq!(packs.stop_quick_peek(), Some(rollback));
}

#[test]
fn listing_action_borrows_only_the_displayed_release_from_the_verified_catalog() {
    use super::render_helpers::ListingKey;

    let catalog = signed_catalog();
    for entry in &catalog.payload.packs {
        let key = ListingKey::new(entry);
        assert!(std::ptr::eq(key.resolve(&catalog).unwrap(), entry));
        let mut stale = entry.clone();
        stale.version.push_str("-other");
        assert!(ListingKey::new(&stale).resolve(&catalog).is_none());
        stale.version.clone_from(&entry.version);
        stale.sha256.clear();
        assert!(ListingKey::new(&stale).resolve(&catalog).is_none());
        stale.sha256.clone_from(&entry.sha256);
        stale.kind = match stale.kind {
            AddonKind::Extension => AddonKind::Pack,
            AddonKind::Pack => AddonKind::Extension,
        };
        assert!(ListingKey::new(&stale).resolve(&catalog).is_none());
    }
}

#[gpui_kit::test]
fn catalog_browser_renders_cards_quick_peek_and_routes_extension_install(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let verified = signed_catalog();
    let installed = vec![InstalledAddonRef {
        id: "community.revoked-pack".into(),
        version: "1.0.0".into(),
        kind: AddonKind::Pack,
    }];
    let mut state = CatalogState::default();
    state.apply_verified_catalog(&verified, None, &installed);

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(720.)),
            cx,
        ))),
        ..Default::default()
    });
    let verified_for_view = Arc::clone(&verified);
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view =
                cx.new(|_| CatalogBrowserView::new(state).with_verified_catalog(verified_for_view));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("open catalog test window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    for sel in [
        "addons-catalog-browser",
        "catalog-card-community.ember-dusk",
        "catalog-peek-community.ember-dusk",
        "catalog-try-community.ember-dusk",
        "catalog-card-community.hltb",
        "catalog-install-community.hltb",
        "catalog-card-community.revoked-pack",
    ] {
        let bounds = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("expected {sel} to render"));
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    }

    // Critically revoked pack must NOT render Quick Peek or Try buttons.
    assert!(
        vcx.debug_bounds("catalog-peek-community.revoked-pack")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("catalog-try-community.revoked-pack")
            .is_none()
    );

    // Clicking Quick Peek on a valid pack activates Stage 0 SeedPeek in 1 frame
    // without downloading any .zip and mounts the TrialBar factory.
    vcx.update(|w, cx| {
        assert!(crate::trial_bar::trial_bar_view(PackApplyCallbacks::default(), w, cx).is_none());
    });
    let peek_bounds = vcx
        .debug_bounds("catalog-peek-community.ember-dusk")
        .expect("peek button bounds");
    vcx.simulate_click(peek_bounds.center(), Modifiers::default());
    vcx.run_until_parked();

    vcx.update(|w, cx| {
        let state = crate::trial_bar::current_trial_state(cx);
        assert_eq!(state.mode, TrialBarMode::SeedPeek);
        assert_eq!(state.pack_id, "community.ember-dusk");
        assert!(crate::trial_bar::trial_bar_view(PackApplyCallbacks::default(), w, cx).is_some());

        // Critically revoked entries must still be rejected if invoked directly.
        let err = crate::trial_bar::trigger_quick_peek(
            &verified,
            "community.revoked-pack",
            &PackApplyCallbacks::default(),
            w,
            cx,
        );
        assert!(err.is_err());

        // No installed desktop or icons and no files to release. Close on the
        // same event, without touching a full trial's on-disk sentinel.
        let callbacks = PackApplyCallbacks {
            clear_trial_sentinel: Some(Arc::new(|| panic!("no sentinel for a color peek"))),
            ..Default::default()
        };
        crate::trial_bar::trigger_discard_trial(callbacks, w, cx);
        assert_eq!(
            crate::trial_bar::current_trial_state(cx).mode,
            TrialBarMode::None
        );
        assert_eq!(irori_ui::pack_theme::active_pack_revision(cx), 0);
        assert_eq!(
            crate::trial_bar::ensure_runtime(cx).packs.preview_stamp(),
            irori_packs::composition::PreviewStamp::Saved
        );
    });

    // A listing first opens the signed static preview. No bytes or worker
    // are requested merely by looking at an extension.
    let install_bounds = vcx
        .debug_bounds("catalog-install-community.hltb")
        .expect("install button bounds");
    vcx.simulate_click(install_bounds.center(), Modifiers::default());
    let mut dialog_opened = false;
    for _ in 0..80 {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        if vcx.update(|w, cx| w.has_active_dialog(cx)) {
            dialog_opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        dialog_opened,
        "extension install button should open the static listing"
    );
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("addon-preview-install-community.hltb")
            .is_some()
    );
    assert!(vcx.debug_bounds("addon-consent-approve").is_none());
}

#[cfg(target_os = "linux")]
#[path = "preview_benchmark_tests.rs"]
mod preview_benchmark;

fn large_localized_catalog(count: usize) -> Arc<VerifiedCatalog> {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (sha, sig) = cat_key.sign_package_bytes(b"pack-zip");
    let mut packs = Vec::with_capacity(count);
    for i in 0..count {
        let mut l10n = BTreeMap::new();
        l10n.insert(
            "de".into(),
            irori_packs::LocalizedEntry {
                name: Some(format!("Erweitertes Community-Designpaket Nummer {i:02}")),
                description: Some(
                    "Ausführliche deutsche Beschreibung mit Symbolen, Controller-Glyphen und Klangprofilen"
                        .into(),
                ),
            },
        );
        l10n.insert(
            "ru".into(),
            irori_packs::LocalizedEntry {
                name: Some(format!("Расширенная тема оформления сообщества №{i:02}")),
                description: Some(
                    "Подробное описание на русском языке со значками и звуками интерфейса".into(),
                ),
            },
        );
        packs.push(CatalogPackEntry {
            id: format!("community.pack-{i:02}"),
            name: format!("Community Pack {i:02}"),
            version: "1.2.3".into(),
            description: "Full theme pack with custom icons, glyphs, and audio cues".into(),
            author: "Alexandrina".into(),
            kind: AddonKind::Pack,
            targets: vec![PackTarget::Desktop, PackTarget::Bigpicture],
            download_url: format!("{CATALOG_BASE_URL}/packs/pack-{i:02}.irori-pack.zip"),
            sha256: sha.clone(),
            package_signature: sig.to_base64(),
            package_key_id: None,
            permissions: None,
            size_bytes: 128 * 1024,
            seed: Some(sample_seed()),
            preview_url: None,
            details: None,
            tags: vec!["icons".into(), "glyphs".into(), "sounds".into()],
            l10n,
        });
    }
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
        seq: 42,
        issued_at: BASE_NOW - 60,
        expires_at: BASE_NOW + 3600,
        key_id: "cat-2026".into(),
        revoked: Vec::new(),
        packs,
    };
    let env = CatalogEnvelope::sign(&payload, &cat_key).unwrap();
    Arc::new(verify_catalog_envelope(&trust, &env, BASE_NOW).unwrap())
}

#[gpui_kit::test]
fn catalog_virtual_grid_memoizes_renders_without_clipping_and_scrolls_arrows(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let verified = large_localized_catalog(24);
    let mut base_state = CatalogState::default();
    base_state.apply_verified_catalog(&verified, None, &[]);

    // Single-pass filter counts must match per-filter count_for_filter.
    let all_counts = base_state.count_all_filters();
    for (idx, filter) in CatalogTargetFilter::ALL.into_iter().enumerate() {
        assert_eq!(all_counts[idx], base_state.count_for_filter(filter));
    }

    let prev_lang = irori_ui::i18n::language();
    irori_ui::i18n::set_language("de");

    for (w, h, expect_virtualized) in [
        (960., 600., true),
        (1280., 800., true),
        (3440., 1440., false),
    ] {
        let state = base_state.clone();
        let cat = Arc::clone(&verified);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            ..Default::default()
        });
        let view_slot: Arc<std::sync::Mutex<Option<Entity<CatalogBrowserView>>>> =
            Arc::new(std::sync::Mutex::new(None));
        let slot_clone = Arc::clone(&view_slot);
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, move |window, cx| {
                let view = cx.new(|_| CatalogBrowserView::new(state).with_verified_catalog(cat));
                *slot_clone.lock().unwrap() = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .expect("open viewport test window")
        });

        let mut vcx = VisualTestContext::from_window(handle, cx);
        for _ in 0..3 {
            vcx.update(|w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            });
            vcx.run_until_parked();
        }

        const CARD_SELS: [&str; 24] = [
            "catalog-card-community.pack-00",
            "catalog-card-community.pack-01",
            "catalog-card-community.pack-02",
            "catalog-card-community.pack-03",
            "catalog-card-community.pack-04",
            "catalog-card-community.pack-05",
            "catalog-card-community.pack-06",
            "catalog-card-community.pack-07",
            "catalog-card-community.pack-08",
            "catalog-card-community.pack-09",
            "catalog-card-community.pack-10",
            "catalog-card-community.pack-11",
            "catalog-card-community.pack-12",
            "catalog-card-community.pack-13",
            "catalog-card-community.pack-14",
            "catalog-card-community.pack-15",
            "catalog-card-community.pack-16",
            "catalog-card-community.pack-17",
            "catalog-card-community.pack-18",
            "catalog-card-community.pack-19",
            "catalog-card-community.pack-20",
            "catalog-card-community.pack-21",
            "catalog-card-community.pack-22",
            "catalog-card-community.pack-23",
        ];
        const TRY_SELS: [&str; 24] = [
            "catalog-try-community.pack-00",
            "catalog-try-community.pack-01",
            "catalog-try-community.pack-02",
            "catalog-try-community.pack-03",
            "catalog-try-community.pack-04",
            "catalog-try-community.pack-05",
            "catalog-try-community.pack-06",
            "catalog-try-community.pack-07",
            "catalog-try-community.pack-08",
            "catalog-try-community.pack-09",
            "catalog-try-community.pack-10",
            "catalog-try-community.pack-11",
            "catalog-try-community.pack-12",
            "catalog-try-community.pack-13",
            "catalog-try-community.pack-14",
            "catalog-try-community.pack-15",
            "catalog-try-community.pack-16",
            "catalog-try-community.pack-17",
            "catalog-try-community.pack-18",
            "catalog-try-community.pack-19",
            "catalog-try-community.pack-20",
            "catalog-try-community.pack-21",
            "catalog-try-community.pack-22",
            "catalog-try-community.pack-23",
        ];

        let mut rendered = 0usize;
        for (card_sel, try_sel) in CARD_SELS.into_iter().zip(TRY_SELS) {
            if let Some(card_b) = vcx.debug_bounds(card_sel) {
                rendered += 1;
                assert!(
                    card_b.size.width > px(0.) && card_b.size.height > px(0.),
                    "{card_sel} must have non-zero size at {w}x{h}"
                );
                let btn_b = vcx
                    .debug_bounds(try_sel)
                    .unwrap_or_else(|| panic!("{try_sel} must render inside {card_sel}"));
                assert!(
                    btn_b.bottom() <= card_b.bottom() + px(1.),
                    "{try_sel} clipped past bottom of {card_sel} at {w}x{h}: btn={btn_b:?}, card={card_b:?}"
                );
            }
        }
        assert!(rendered > 0, "at least one card must render at {w}x{h}");
        if expect_virtualized {
            assert!(
                rendered < 24,
                "virtualized catalog at {w}x{h} should mount only visible rows, got {rendered}/24"
            );
            // Arrow-key navigation downward must scroll an off-screen card into view,
            // and the attached vertical scrollbar must report scrollable overflow.
            let view = view_slot.lock().unwrap().clone().expect("catalog view");
            vcx.update(|_, cx| {
                use gpui_kit::component::scroll::ScrollbarHandle as _;
                let scroll = &view.read(cx).scroll;
                assert!(
                    scroll.content_size().height > scroll.viewport_bounds().size.height,
                    "virtualized catalog at {w}x{h} must expose scrollable height for vertical_scrollbar"
                );
            });
            assert!(
                vcx.debug_bounds("catalog-card-community.pack-23").is_none(),
                "last card should start off-screen at {w}x{h}"
            );
            vcx.update(|w, cx| {
                let first_handle = view.read(cx).card_focus_handles[0].clone();
                first_handle.focus(w, cx);
                w.refresh();
                let _ = w.draw(cx);
            });
            for _ in 0..24 {
                vcx.simulate_keystrokes("down");
                vcx.update(|w, cx| {
                    w.refresh();
                    let _ = w.draw(cx);
                });
                vcx.run_until_parked();
                if vcx.debug_bounds("catalog-card-community.pack-23").is_some() {
                    break;
                }
            }
            assert!(
                vcx.debug_bounds("catalog-card-community.pack-23").is_some(),
                "pressing Down must scroll off-screen last card into view at {w}x{h}"
            );
        }
    }

    irori_ui::i18n::set_language(&prev_lang);
}

#[test]
#[ignore = "manual update index timing"]
fn measure_catalog_update_index() {
    let catalog = large_localized_catalog(200);
    let installed = catalog
        .payload
        .packs
        .iter()
        .take(100)
        .map(|p| InstalledAddonRef {
            id: p.id.clone(),
            version: "1.2.0".into(),
            kind: p.kind,
        })
        .collect::<Vec<_>>();
    let mut state = CatalogState::default();
    state.apply_verified_catalog(&catalog, None, &installed);
    state.show_updates(true);
    let mut cache = CatalogDerivedCache::default();
    cache.sync(&state, "de");
    assert_eq!(cache.visible.len(), 100);
    let mut fresh = vec![];
    let mut cached = vec![];
    for pass in 0..12 {
        let start = std::time::Instant::now();
        for _ in 0..100 {
            state.index_installed(&installed);
            std::hint::black_box(state.visible_indices_for_locale("de"));
        }
        let cold = start.elapsed();
        cache.sync(&state, "de");
        let start = std::time::Instant::now();
        for _ in 0..100 {
            cache.sync(&state, "de");
            std::hint::black_box(&cache.visible);
        }
        if pass > 0 {
            cached.push(start.elapsed());
            fresh.push(cold);
        }
    }
    cached.sort();
    fresh.sort();
    println!(
        "200 listings/100 installed x100: rebuild {:?}, unchanged {:?}",
        fresh[5], cached[5]
    );
}
