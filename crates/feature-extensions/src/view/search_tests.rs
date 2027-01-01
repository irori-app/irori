use super::*;
use gpui_kit::component::Root;
use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions, px, size};

#[gpui_kit::test]
fn search_hint_has_room_beside_tabs_or_wraps_as_one_field(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::catalog::tests::ensure_catalog_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let addons = cx.new(|cx| AddonsView::new(window, cx));
            cx.new(|cx| Root::new(addons, window, cx))
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for (width, height, scale) in [
        (620., 600., 16.),
        (960., 600., 16.),
        (1280., 800., 20.),
        (1920., 1080., 24.),
    ] {
        vcx.simulate_resize(size(px(width), px(height)));
        vcx.run_until_parked();
        let minimum = vcx.update(|window, cx| {
            window.set_rem_size(px(scale));
            window.refresh();
            let _ = window.draw(cx);
            let hint = t("settings.addons.runtime.search");
            window.rem_size() * search_width(window, hint)
        });
        let field = vcx.debug_bounds("addons-search").unwrap();
        let view = vcx.debug_bounds("addons-view").unwrap();
        assert!(field.size.width + px(1.) >= minimum);
        assert!(field.right() <= view.right());
        assert!(field.left() >= view.left());
    }
}

#[gpui_kit::test]
fn offline_starters_survive_a_verified_catalog_without_these_listings(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::catalog::tests::ensure_catalog_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        crate::trial_bar::set_cached_verified_catalog(
            crate::catalog::tests::signed_catalog(),
            None,
            cx,
        );
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let addons = cx.new(|cx| AddonsView::new(window, cx));
            cx.new(|cx| Root::new(addons, window, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.simulate_resize(size(px(1280.), px(800.)));
    for _ in 0..100 {
        v.run_until_parked();
        v.update(|w, cx| {
            w.refresh();
            drop(w.draw(cx));
        });
        if v.debug_bounds("offline-starter").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let button = v.debug_bounds("offline-starter").expect("offline example");
    assert!(v.debug_bounds("pick-install").is_none());
    v.simulate_click(button.center(), gpui_kit::Modifiers::default());
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        drop(w.draw(cx));
    });
    assert!(v.debug_bounds("studio-close").is_some());
}
