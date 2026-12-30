use super::*;
use crate::catalog::{CatalogBrowserView, tests::ensure_catalog_test_paths};
use gpui_kit::{
    Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    component::Root, px, size,
};
use irori_packs::PackManifest;
use serde_json::json;

#[gpui_kit::test]
fn keyboard_controller_keys_and_clicks_share_one_cancelable_draft(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let packs = b.packs.clone();
    let settings = b.settings.clone();
    assert!(packs.packs_root().starts_with(std::env::temp_dir()));
    std::fs::create_dir_all(packs.packs_root()).unwrap();
    let tmp = tempfile::Builder::new()
        .prefix("community.aurora")
        .rand_bytes(0)
        .tempdir_in(packs.packs_root())
        .unwrap();
    let dir = tmp.path();
    std::fs::write(
        dir.join("manifest.json"),
        include_bytes!("../../../packs/examples/aurora/manifest.json"),
    )
    .unwrap();
    packs.invalidate_inventory();
    let inv = packs.inventory();
    let installed = &inv.get("community.aurora").unwrap().manifest;
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| CatalogBrowserView::default());
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let m = PackManifest::parse_bytes(include_bytes!(
        "../../../packs/examples/aurora/manifest.json"
    ))
    .unwrap();
    let fields = m.options.as_ref().unwrap().fields.clone();
    let subject = Subject {
        profile: None,
        title: m.name,
        id: m.id,
        schema: *m.options.unwrap(),
        source: Source::Theme(inv.revision()),
        hints: None,
    };
    let view = v.update(|w, cx| open_options(subject, Selection::default(), w, cx));
    let value =
        |v: &mut VisualTestContext, i: usize| v.update(|_, cx| view.read(cx).draft.get(&fields[i]));
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(v.debug_bounds("author-save").is_some());
    v.simulate_keystrokes("right right right right right");
    assert_eq!(value(&mut v, 0), 6);
    v.simulate_keystrokes("ctrl-enter");
    assert_eq!(value(&mut v, 0), 2);
    v.simulate_keystrokes("down right down left");
    assert_eq!(value(&mut v, 1), 6);
    assert_eq!(value(&mut v, 2), "#171822");
    v.simulate_keystrokes("pagedown right pagedown left");
    assert_eq!(value(&mut v, 2), "#261822");
    v.simulate_keystrokes("down right down right");
    assert_eq!(value(&mut v, 3), true);
    assert_eq!(value(&mut v, 4), "compact");
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let pos = v.debug_bounds("author-more-5").unwrap().center();
    v.simulate_click(pos, Modifiers::default());
    v.run_until_parked();
    assert_eq!(value(&mut v, 5), "compact");
    v.simulate_keystrokes("backspace");
    assert_eq!(value(&mut v, 5), json!("comfortable"));
    v.simulate_keystrokes("escape");
    v.run_until_parked();
    v.update(|w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert_eq!(view.read(cx).saved, Selection::default());
    });
    assert_eq!(packs.load_options(installed).unwrap(), Selection::default());
    v.update(|w, cx| pack(installed.id.clone(), None, w, cx));
    for _ in 0..120 {
        v.run_until_parked();
        if v.update(|w, cx| w.has_active_dialog(cx)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    v.update(|w, cx| {
        assert!(w.has_active_dialog(cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    v.simulate_keystrokes("right enter");
    for _ in 0..120 {
        v.run_until_parked();
        if v.update(|w, cx| !w.has_active_dialog(cx)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(packs.load_options(installed).unwrap().get(&fields[0]), 3);
    assert!(!v.update(|w, cx| w.has_active_dialog(cx)));
    // Once profiles are available, the same controls inherit the old value.
    // Cancel never creates an override, Save changes only the current look.
    use irori_settings_schema::settings::ThemeProfile;
    let old = settings.app().ui.clone();
    let desk = ThemeProfile::capture("Desktop".into(), &old);
    settings.update_app(|app| app.ui.theme_profiles.push(desk.clone()));
    let layer = || {
        ProfileOptions::for_theme(
            &settings.app().ui,
            installed,
            packs.load_options(installed).unwrap(),
        )
        .unwrap()
        .1
    };
    let mut edit = |keys: &str| {
        v.update(|w, cx| pack(installed.id.clone(), None, w, cx));
        for open in [true, false] {
            for _ in 0..120 {
                v.run_until_parked();
                if v.update(|w, cx| w.has_active_dialog(cx)) == open {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(v.update(|w, cx| w.has_active_dialog(cx)), open);
            if open {
                v.update(|w, cx| {
                    w.refresh();
                    let _ = w.draw(cx);
                });
                v.simulate_keystrokes(keys);
            }
        }
    };
    edit("right escape");
    assert!(!layer().overridden(&fields[0]));
    edit("right enter");
    assert_eq!(layer().get(&fields[0]), 4);
    assert_eq!(settings.app().ui.theme_profiles.last(), Some(&desk));
    assert_eq!(packs.load_options(installed).unwrap().get(&fields[0]), 3);
    edit("backspace enter");
    assert!(!layer().overridden(&fields[0]));
    assert_eq!(settings.app().ui.pack_slots, old.pack_slots);
    assert_eq!(packs.load_options(installed).unwrap().get(&fields[0]), 3);
    settings.update_app(|app| app.ui = old);
}
