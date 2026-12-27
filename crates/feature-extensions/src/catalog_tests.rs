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

fn ensure_catalog_test_paths() -> &'static std::path::Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp catalog test dir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });
    dir.path()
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

fn signed_catalog() -> Arc<VerifiedCatalog> {
    let root_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let cat_key = Ed25519SigningKey::generate_ephemeral().unwrap();
    let (sha_pack, sig_pack) = cat_key.sign_package_bytes(b"pack-zip");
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
            size_bytes: 64 * 1024,
            seed: Some(sample_seed()),
            preview_url: None,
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
            size_bytes: 24 * 1024,
            seed: None,
            preview_url: None,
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
            size_bytes: 16 * 1024,
            seed: Some(sample_seed()),
            preview_url: None,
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
    let trust = AddonsTrustState::from_bootstrap_root(root).unwrap();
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
    let env = CatalogEnvelope::sign(&payload, &cat_key).unwrap();
    Arc::new(verify_catalog_envelope(&trust, &env, BASE_NOW).unwrap())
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
    });

    // Clicking Install on an extension routes directly to crate::addon_modal::open_addon_modal
    // (or crate::consent_modal when a pending upgrade exists) opening a dialog on Root.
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
        "extension install button should open addon/consent modal"
    );
}
