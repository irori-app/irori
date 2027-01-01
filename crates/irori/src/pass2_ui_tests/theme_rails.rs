//! Measure real controls. Keep expected values independent of the resolver so
//! a dropped .gap() or a changed native fallback cannot pass by construction.
use super::*;
use irori_ui::{
    pack_theme::{
        LoadedDesktopPack,
        scenes::{Anchor, Preset},
        stage_active_pack,
    },
    theme_registry::Template,
};

fn fixture(gap: Option<f32>, inset: Option<f32>, swap: bool) -> LoadedDesktopPack {
    let mut pack = LoadedDesktopPack {
        manifest: serde_json::from_slice(include_bytes!(
            "../../../packs/examples/compact/manifest.json"
        ))
        .unwrap(),
        dir: Default::default(),
        discovered: Default::default(),
        parts: None,
        is_dev: true,
    };
    let make = |template: Template| {
        let mut design = Preset::Compact.scene(template);
        let root = &mut design.composition.as_mut().unwrap().root;
        root.style.gap = gap;
        let owner = root.find_mut(template.rail().unwrap().block.id()).unwrap();
        owner.style.inset = inset;
        if template == Template::Settings && swap {
            owner.style.align = Some(Anchor::End);
        }
        design
    };
    pack.manifest.extra.insert(
        "scenes".into(),
        serde_json::json!({
            "desktop.navigation":make(Template::Navigation),
            "desktop.settings":make(Template::Settings)
        }),
    );
    pack
}

#[gpui_kit::test]
fn native_rail_spacing_changes_real_desktop_rows_and_restores(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
        for id in ["desktop.navigation", "desktop.settings"] {
            s.ui.scenes.update(id, |choice| choice.layout = true);
        }
    });
    cx.update(init_shell_features);
    let shell = open_shell(1440., 960., cx);
    for (id, first, second, default, limit) in [
        (
            "desktop.navigation",
            "nav-library",
            "nav-downloads",
            0.25,
            0.65,
        ),
        (
            "desktop.settings",
            "settings-row-media",
            "settings-row-storage",
            0.125,
            0.75,
        ),
    ] {
        if id == "desktop.settings" {
            cx.update(|cx| nav::navigate(Route::Settings("general".into()), cx));
        }
        for (pack, expected, swap) in [
            (Some(fixture(None, None, false)), default, false),
            (Some(fixture(Some(0.), None, false)), 0., false),
            (Some(fixture(Some(4.), None, false)), limit, false),
            (Some(fixture(Some(4.), Some(0.375), true)), 0.375, true),
            (Some(fixture(Some(0.), Some(4.), false)), limit, false),
            (None, default, false),
        ] {
            cx.update(|cx| stage_active_pack(pack, cx));
            redraw(cx, shell);
            let mut v = VisualTestContext::from_window(shell, cx);
            let rem = v.update(|w, _| f32::from(w.rem_size()));
            let a = v
                .debug_bounds(first)
                .unwrap_or_else(|| panic!("{id} missing {first}"));
            let b = v
                .debug_bounds(second)
                .unwrap_or_else(|| panic!("{id} missing {second}"));
            let measured = f32::from(b.top() - a.bottom());
            assert!(
                (measured - expected * rem).abs() <= 1.,
                "{id} gap: expected {expected} rem at {rem}px, rendered {measured}px"
            );
            if id == "desktop.settings" {
                let setup = v.debug_bounds("settings-row-emulators").unwrap();
                assert_eq!(setup.top() > a.top(), swap, "{id} groups.align");
            }
        }
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn native_rail_motion_does_not_borrow_a_disabled_event(cx: &mut TestAppContext) {
    use irori_ui::pack_theme::scenes::motion::{Effect, Event, Motion, Rule};
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.disable_animations = false;
        s.ui.reduce_motion = false;
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        for id in ["desktop.navigation", "desktop.settings"] {
            s.ui.scenes.update(id, |p| {
                p.motion = true;
                p.layout = true;
            });
        }
    });
    cx.update(init_shell_features);
    let mount = |cx: &mut TestAppContext, disabled| {
        let mut pack = fixture(None, None, false);
        for (id, template) in [
            ("desktop.navigation", Template::Navigation),
            ("desktop.settings", Template::Settings),
        ] {
            let mut scene = Preset::Compact.scene(template);
            let mut rules = vec![];
            for event in [Event::Page, Event::Select, Event::Move] {
                let mut r = Rule::preset(event, "surface", false);
                if event == disabled {
                    r.effect = Effect::None;
                }
                rules.push(r);
            }
            scene.motion = Some(Motion { version: 1, rules });
            scene.prepare(id).unwrap();
            pack.manifest.extra.get_mut("scenes").unwrap()[id] = serde_json::json!(scene);
        }
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            stage_active_pack(Some(pack), cx);
        });
    };
    mount(cx, Event::Select);
    let handle = open_shell(1440., 960., cx);
    let mut v = VisualTestContext::from_window(handle, cx);
    let draw = |v: &mut VisualTestContext| {
        v.run_until_parked();
        v.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    };
    assert!(
        v.debug_bounds("scene-playing-nav-page").is_some(),
        "navigation page"
    );
    let rail_before = v.debug_bounds("main-sidebar").unwrap();
    let downloads = v.debug_bounds("nav-downloads").unwrap();
    v.simulate_mouse_move(downloads.center(), None, Modifiers::default());
    draw(&mut v);
    assert!(
        v.debug_bounds("scene-playing-nav-move").is_some(),
        "pointer entry"
    );
    v.update(|_, cx| nav::navigate(Route::Downloads, cx));
    draw(&mut v);
    assert!(
        v.debug_bounds("scene-playing-nav-move").is_none(),
        "select is off, do not borrow motion"
    );
    assert!(v.debug_bounds("scene-playing-nav-select").is_none());
    let rail_after = v.debug_bounds("main-sidebar").unwrap();
    let activated = v.debug_bounds("nav-downloads").unwrap();
    assert_eq!(activated.origin, downloads.origin);
    assert_eq!(activated.size.height, downloads.size.height);
    assert_eq!(
        rail_after.right() - activated.right(),
        rail_before.right() - downloads.right(),
        "row must follow the rail without changing its hit box: {rail_before:?} {downloads:?} {rail_after:?} {activated:?}"
    );
    v.update(|_, cx| nav::navigate(Route::Settings("general".into()), cx));
    draw(&mut v);
    let row = v.debug_bounds("settings-row-media").unwrap();
    v.simulate_mouse_move(row.center(), None, Modifiers::default());
    draw(&mut v);
    assert!(
        v.debug_bounds("scene-playing-settings-move").is_some(),
        "settings hover"
    );
    v.update(|_, cx| nav::navigate(Route::Settings("media".into()), cx));
    draw(&mut v);
    assert!(v.debug_bounds("scene-playing-settings-select").is_none());
    assert!(v.debug_bounds("scene-playing-settings-move").is_none());
    mount(cx, Event::Move);
    let mut v = VisualTestContext::from_window(handle, cx);
    v.update(|_, cx| nav::navigate(Route::Library, cx));
    draw(&mut v);
    assert!(
        v.debug_bounds("scene-playing-nav-select").is_some(),
        "select without move"
    );
    v.simulate_mouse_move(downloads.center(), None, Modifiers::default());
    draw(&mut v);
    assert!(v.debug_bounds("scene-playing-nav-move").is_none());
    v.update(|_, cx| cx.set_reduce_motion(true));
    draw(&mut v);
    assert!(v.debug_bounds("scene-playing-nav-select").is_none());
    v.update(|_, cx| cx.set_reduce_motion(false));
    draw(&mut v);
    assert!(
        v.debug_bounds("scene-playing-nav-select").is_none(),
        "do not replay cancelled selection"
    );
}

#[gpui_kit::test]
fn title_links_move_native_destinations_and_restore_with_the_theme(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.reduce_motion = true;
        s.ui.viewer_mode = false;
        s.ui.scenes
            .update("desktop.navigation", |choice| choice.layout = true);
    });
    cx.update(init_shell_features);
    let shell = open_shell(1440., 900., cx);
    let mut pack = fixture(None, None, false);
    let scene = &mut pack.manifest.extra.get_mut("scenes").unwrap()["desktop.navigation"];
    let mut doc: irori_ui::pack_theme::scenes::Scene =
        serde_json::from_value(scene.clone()).unwrap();
    let node = doc
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("links")
        .unwrap();
    node.style.title_links = Some(
        serde_json::from_value(serde_json::json!(["stores", "downloads", "settings"])).unwrap(),
    );
    *scene = serde_json::to_value(doc).unwrap();
    cx.update(|cx| stage_active_pack(Some(pack), cx));
    redraw(cx, shell);
    {
        let mut v = VisualTestContext::from_window(shell, cx);
        for width in [1440., 960.] {
            v.simulate_resize(gpui_kit::size(px(width), px(780.)));
            v.run_until_parked();
            let stores = v.debug_bounds("nav-stores").unwrap();
            let downloads = v.debug_bounds("nav-downloads").unwrap();
            let settings = v.debug_bounds("nav-settings").unwrap();
            let library = v.debug_bounds("nav-library").unwrap();
            let search = v.debug_bounds("open-palette").unwrap();
            assert!(stores.bottom() <= library.top());
            assert!(stores.left() >= search.right());
            assert!(stores.right() <= downloads.left() && downloads.right() <= settings.left());
            assert!(settings.right() < px(width));
            assert_eq!(stores.size.width, stores.size.height);
            if width == 960. {
                let footer = v.debug_bounds("big-picture").unwrap();
                assert_eq!(library.size.width, library.size.height);
                assert_eq!(footer.size, library.size);
                assert_eq!(footer.center().x, library.center().x);
            }
        }
        let stores = v.debug_bounds("nav-stores").unwrap();
        v.simulate_click(stores.center(), Modifiers::default());
        v.run_until_parked();
        assert_eq!(
            v.read(|cx| nav::navigator(cx).read(cx).current().clone()),
            Route::Stores
        );
    }
    cx.update(|cx| stage_active_pack(None, cx));
    redraw(cx, shell);
    let mut v = VisualTestContext::from_window(shell, cx);
    assert!(
        v.debug_bounds("nav-stores").unwrap().top()
            >= v.debug_bounds("nav-downloads").unwrap().bottom()
    );
}

#[gpui_kit::test]
fn search_and_shortcuts_share_three_zones_without_covering_window_actions(cx: &mut TestAppContext) {
    use irori_ui::pack_theme::scenes::{NavLink::*, TitleLinks, TitleZone::*};
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.reduce_motion = true;
        s.ui.viewer_mode = false;
        s.ui.scenes
            .update("desktop.navigation", |choice| choice.layout = true);
    });
    cx.update(init_shell_features);
    let shell = open_shell(1440., 900., cx);
    for zone in [Left, Center, Right] {
        let mut pack = fixture(None, None, false);
        let scene = &mut pack.manifest.extra.get_mut("scenes").unwrap()["desktop.navigation"];
        let mut doc: irori_ui::pack_theme::scenes::Scene =
            serde_json::from_value(scene.clone()).unwrap();
        let node = doc
            .composition
            .as_mut()
            .unwrap()
            .root
            .find_mut("links")
            .unwrap();
        node.style.title_links = Some(
            TitleLinks::default()
                .place(Library, Some(Left), None)
                .place(Stores, Some(Center), None)
                .place(Downloads, Some(Right), None)
                .place(Settings, Some(Right), None)
                .place(Search, Some(zone), Some(Settings)),
        );
        *scene = serde_json::to_value(doc).unwrap();
        cx.update(|cx| stage_active_pack(Some(pack), cx));
        redraw(cx, shell);
        let mut v = VisualTestContext::from_window(shell, cx);
        for width in [1440., 960.] {
            v.simulate_resize(size(px(width), px(780.)));
            v.run_until_parked();
            let search = v.debug_bounds("open-palette").unwrap();
            let library = v.debug_bounds("nav-library").unwrap();
            let stores = v.debug_bounds("nav-stores").unwrap();
            let downloads = v.debug_bounds("nav-downloads").unwrap();
            let settings = v.debug_bounds("nav-settings").unwrap();
            assert!(v.debug_bounds("open-palette-kbd").is_none());
            assert_eq!(search.size.width, search.size.height);
            for link in [library, stores, downloads, settings] {
                assert_eq!(link.size, search.size);
                assert_eq!(link.center().y, search.center().y);
            }
            assert!(library.right() <= stores.left() && stores.right() <= downloads.left());
            assert!(downloads.right() <= settings.left() && settings.right() < px(width));
            let (prev, next) = match zone {
                Left => (library, stores),
                Center => (stores, downloads),
                Right => (downloads, settings),
            };
            assert!(
                prev.right() <= search.left() && search.right() <= next.left(),
                "{zone:?} at {width}: {prev:?} {search:?} {next:?}"
            );
        }
        let search = v.debug_bounds("open-palette").unwrap();
        v.simulate_click(search.center(), Modifiers::default());
        v.run_until_parked();
        assert!(v.update(|w, cx| w.has_active_dialog(cx)));
        v.simulate_keystrokes("escape");
        v.run_until_parked();
    }
    cx.update(|cx| stage_active_pack(None, cx));
    redraw(cx, shell);
    let mut v = VisualTestContext::from_window(shell, cx);
    assert!(v.debug_bounds("open-palette-kbd").is_some());
}
