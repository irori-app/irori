use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_packs::TrialCompareView;
use irori_ui::hooks::PackApplyCallbacks;

use super::*;
use crate::state::catalog_state::{TrialBarSnapshot, TrialBarState};

#[gpui_kit::test]
fn trial_bar_view_returns_none_when_idle_and_renders_when_active(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(160.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            let snap = TrialBarSnapshot::from_compare_view(
                "community.ember-dusk".into(),
                "Ember Dusk".into(),
                TrialCompareView::Trial,
            );
            cx.new(|_| TrialBarView::new(snap, PackApplyCallbacks::default()))
        })
        .expect("open trial bar test window")
    });

    cx.update_window(handle, |_, window, cx| {
        assert!(trial_bar_view(PackApplyCallbacks::default(), window, cx).is_none());
    })
    .expect("window alive");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    for selector in [
        "addons-trial-bar",
        "trial-bar-compare",
        "trial-bar-keep",
        "trial-bar-discard",
    ] {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected {selector} to render"));
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    }
}

#[gpui_kit::test]
fn seed_peek_hides_compare_and_keep_buttons(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut state = TrialBarState::default();
    state.enter_seed_peek(
        "community.ember-dusk".into(),
        "Ember Dusk".into(),
        "1.0.0".into(),
    );

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(160.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| TrialBarView::from_state(state, PackApplyCallbacks::default()))
        })
        .expect("open seed peek bar test window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("addons-trial-bar").is_some());
    assert!(vcx.debug_bounds("trial-bar-discard").is_some());
    assert!(vcx.debug_bounds("trial-bar-compare").is_none());
    assert!(vcx.debug_bounds("trial-bar-keep").is_none());
}

#[gpui_kit::test]
fn clear_idle_catalog_cache_drops_when_idle_and_keeps_during_active_trial(cx: &mut TestAppContext) {
    use std::sync::OnceLock;

    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let _dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("tempdir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });

    let catalog = Arc::new(irori_packs::VerifiedCatalog {
        envelope: irori_packs::CatalogEnvelope {
            key_id: "test-key".into(),
            signature: String::new(),
            payload: String::new(),
        },
        payload: irori_packs::CatalogPayload {
            seq: 42,
            issued_at: 0,
            expires_at: i64::MAX,
            key_id: "test-key".into(),
            packs: Vec::new(),
            revoked: Vec::new(),
        },
        verified_at: 100,
    });

    cx.update(|cx| {
        set_cached_verified_catalog(Arc::clone(&catalog), None, cx);
        assert!(cached_verified_catalog(cx).is_some());

        // Active SeedPeek must keep verified_catalog intact across eviction.
        ensure_runtime(cx).state.enter_seed_peek(
            "community.ember-dusk".into(),
            "Ember Dusk".into(),
            "1.0.0".into(),
        );
        clear_idle_catalog_cache(cx);
        assert!(
            cached_verified_catalog(cx).is_some(),
            "active Quick Peek must not lose verified_catalog"
        );

        // Once back to idle, clear_idle_catalog_cache drops verified_catalog.
        ensure_runtime(cx).state = TrialBarState::default();
        clear_idle_catalog_cache(cx);
        assert!(
            cached_verified_catalog(cx).is_none(),
            "idle tray/route eviction must release cached verified_catalog"
        );
    });
}

#[gpui_kit::test]
async fn closing_preview_window_restores_saved_assets_without_overwriting_settings(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let restored = cx.new(|_| false);
    let signal = restored.clone();
    let callbacks = PackApplyCallbacks {
        swap_icon_overlay: Some(std::sync::Arc::new(move |_, cx| {
            signal.update(cx, |done, cx| {
                *done = true;
                cx.notify();
            });
        })),
        ..Default::default()
    };
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let tmp = ROOT.get_or_init(|| tempfile::tempdir().unwrap());
    let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let catalog=irori_packs::VerifiedCatalog{
        envelope: irori_packs::CatalogEnvelope{key_id:"local".into(),signature:String::new(),payload:String::new()},
        payload:irori_packs::CatalogPayload{seq:1, issued_at:0, expires_at:i64::MAX,key_id:"local".into(), revoked:Vec::new(),
            packs:vec![serde_json::from_value(serde_json::json!({
                "name":"Colors","id":"example.colors","version":"1.0.0","download_url":"","sha256":"","package_signature":"",
                "seed":{"background":"#111722","surface":"#202A36","foreground":"#EBF6FA","accent":"#73E3BF"}
            })).unwrap()]},
        verified_at:1,
    };
    let handle = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let state =
                trigger_quick_peek(&Arc::new(catalog), "example.colors", &callbacks, window, cx)
                    .unwrap();
            cx.new(|_| TrialBarView::from_state(state, PackApplyCallbacks::default()))
        })
        .unwrap()
        .0
    });
    assert!(matches!(
        backend.packs.preview_mode(),
        PreviewMode::SeedPeek(_)
    ));
    backend
        .settings
        .update_app(|s| s.ui.pack_slots.icon_pack = Some("example.pin".into()));
    cx.update_window(handle, |_, w, _| w.remove_window())
        .unwrap();
    cx.condition(&restored, |done, _| *done).await;
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!current_trial_state(cx).is_visible());
        assert_eq!(irori_ui::pack_theme::active_pack_revision(cx), 0);
    });
    assert_eq!(backend.packs.preview_mode(), PreviewMode::None);
    assert_eq!(
        backend.settings.app().ui.pack_slots.icon_pack.as_deref(),
        Some("example.pin")
    );
}

#[gpui_kit::test]
fn trial_icon_choice_is_reversible_and_does_not_touch_other_slots(cx: &mut TestAppContext) {
    use irori_packs::composition::IconOverlayStore;
    use irori_settings_schema::settings::PackSlotsPrefs;
    use std::sync::Mutex;
    let tmp = tempfile::tempdir().unwrap();
    let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
    let swaps = Arc::new(Mutex::new(Vec::new()));
    let out = swaps.clone();
    let apply = PackApplyCallbacks {
        swap_icon_overlay: Some(Arc::new(move |icons, _| {
            out.lock().unwrap().push(icons.is_some())
        })),
        invalidate_sound_pack_cache: Some(Arc::new(|| panic!("icons must not stop music"))),
        ..Default::default()
    };
    let mut saved = PackSlotsPrefs {
        primary_pack: Some("example.old".into()),
        icon_pack: Some(PackSlotsPrefs::BUILTIN.into()),
        sound_pack: Some("example.sfx".into()),
        ..Default::default()
    };
    let handle = cx.update(|cx| {
        gpui_kit::init(cx);
        let rt = ensure_runtime(cx);
        rt.state.enter_active_trial("example.color".into(),"Ember".into(),"1.0.0".into());
        let mut icons = IconOverlayStore::default();
        icons.insert_svg("icons/home.svg", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1L8 8Z"/></svg>"#.to_vec()).unwrap();
        rt.cached.icon_choice = Some(runtime::TrialIconChoice {
            pin: PackSlotsPrefs::BUILTIN.into(),
            source: None,
            icons,
            use_trial: false,
        });
        let snapshot = rt.state.clone();
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None,size(px(640.),px(160.)),cx))),
            ..Default::default()
        };
        gpui_kit::open_window(opts,cx,|_,cx| cx.new(|_| {
            let mut view = TrialBarView::from_state(snapshot,apply);
            view.bound_to_runtime = true;
            view
        })).unwrap().0
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    for trial in [true, false, true] {
        let rect = vcx.debug_bounds("trial-bar-icons").unwrap();
        assert!(rect.right() <= px(640.) && rect.bottom() <= px(160.));
        vcx.simulate_click(rect.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let cache = &ensure_runtime(cx).cached;
            assert_eq!(cache.selected_icons().is_some(), trial);
            assert!(cache.original_icons.is_none());
            let mut kept = saved.clone();
            cache.icon_choice.as_ref().unwrap().commit_icons(&mut kept);
            assert_eq!(kept.icon_pack.is_none(), trial);
            assert_eq!(saved.sound_pack, kept.sound_pack);
            assert_eq!(saved.primary_pack, kept.primary_pack);
        });
    }
    assert_eq!(*swaps.lock().unwrap(), [true, false, true]);
    saved.icon_pack = Some("example.newer".into());
    vcx.update(|_, cx| {
        let rt = ensure_runtime(cx);
        rt.cached
            .icon_choice
            .as_ref()
            .unwrap()
            .commit_icons(&mut saved);
        assert_eq!(saved.icon_pack.as_deref(), Some("example.newer"));
        rt.state.compare_view = TrialCompareView::Original;
        cx.refresh_windows();
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("trial-bar-icons").is_none());
}
