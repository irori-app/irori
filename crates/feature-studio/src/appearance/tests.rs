use super::*;
use crate::tests::{SceneHost, ensure_test_paths};
use gpui_kit::{
    Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    component::Root, px, size,
};

pub(super) fn click(v: &mut VisualTestContext, selector: &'static str) {
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let pos = v
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
        .center();
    v.simulate_click(pos, Modifiers::default());
    v.run_until_parked();
}

pub(super) fn settle(v: &mut VisualTestContext, view: &Entity<Sheet>) {
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|_, cx| view.read(cx).busy) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("share operation timed out");
}

#[gpui_kit::test]
fn review_is_isolated_and_edit_invalidates_the_previous_archive(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        let view = open(d, Some(tv), false, w, cx);
        view.read(cx)
            .name
            .clone()
            .update(cx, |v, cx| v.set_value("Lagoon", w, cx));
        view
    });
    v.run_until_parked();
    assert!(v.debug_bounds("share-screen").is_none());
    assert!(v.debug_bounds("share-both").is_none());
    assert!(v.debug_bounds("share-glyph").is_none());
    assert_eq!(
        v.update(|_, cx| view.read(cx).session.current().draft.scope),
        Scope::Desktop
    );
    click(&mut v, "share-icon");
    click(&mut v, "share-rights");
    assert!(v.update(|_, cx| view.read(cx).rights));
    click(&mut v, "share-edit");
    assert!(!v.update(|_, cx| view.read(cx).rights));
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let sheet = view.read(cx);
        let r = sheet.ready.as_ref().unwrap();
        assert_eq!(r.file.manifest().name, "Lagoon");
        assert!(r.file.manifest().desktop.is_some());
        assert!(r.file.manifest().bigpicture.is_none());
        assert!(!r.passed);
    });
    click(&mut v, "share-check");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).ready.as_ref().unwrap().passed));
    let image = v.update(|w, cx| {
        let image = view.read(cx).ready.as_ref().unwrap().image.clone();
        assert!(w.has_image_atlas_entry(&image));
        image
    });
    click(&mut v, "share-edit");
    assert!(v.update(|_, cx| view.read(cx).ready.is_none()));
    v.update(|w, _| assert!(!w.has_image_atlas_entry(&image)));
    click(&mut v, "share-cancel");
    assert!(!v.update(|w, cx| w.has_active_dialog(cx)));
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn studio_history_and_first_release_are_isolated(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(false);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        open(d, Some(tv), true, w, cx)
    });
    // Sample the target only after the dialog reaches its resting position.
    // SlideDown uses a real-time animation alongside the test executor.
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let entrance = *gpui_kit::component::dialog::ANIMATION_DURATION;
    v.executor().advance_clock(entrance);
    std::thread::sleep(entrance);
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    assert_eq!(original.draft.name, "Aurora");
    click(&mut v, "studio-desktop");
    v.simulate_keystrokes("down down down right");
    let after = current(&mut v);
    assert_ne!(after, original);
    v.simulate_keystrokes("ctrl-z");
    assert_eq!(current(&mut v), original);
    click(&mut v, "studio-redo");
    assert_eq!(current(&mut v), after);
    v.simulate_keystrokes("backspace");
    assert_eq!(current(&mut v), original);
    v.simulate_keystrokes("pagedown right");
    assert_ne!(
        current(&mut v).draft.desktop.font,
        original.draft.desktop.font
    );
    click(&mut v, "studio-options");
    v.simulate_keystrokes("right down right");
    assert!(current(&mut v).allow_remix);
    assert_eq!(current(&mut v).controls.len(), 1);
    click(&mut v, "studio-start");
    click(&mut v, "studio-current");
    click(&mut v, "studio-no");
    assert!(current(&mut v).allow_remix);
    click(&mut v, "studio-compare");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().images.is_some()));
    click(&mut v, "share-review");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).ready.is_some()));
    click(&mut v, "share-check");
    settle(&mut v, &view);
    click(&mut v, "studio-release");
    v.update(|w, cx| view.update(cx, |ed, cx| ed.fill_release(w, cx)));
    click(&mut v, "release-review");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).packet_matches()));
    click(&mut v, "release-back");
    click(&mut v, "release-back");
    click(&mut v, "share-edit");
    click(&mut v, "share-cancel");
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn studio_layout_drag_keyboard_and_pad_share_a_draft(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        open(d, Some(tv), true, w, cx)
    });
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    assert_eq!(original.draft.name, "Aurora");
    use crate::host::gamepad;
    use gpui_kit::MouseButton;
    use irori_packs::regions::Block;
    click(&mut v, "studio-layout");
    click(&mut v, "scene-option-0-2");
    click(&mut v, "arrange-showcase");
    let showcase = current(&mut v);
    click(&mut v, "arrange-preview");
    click(&mut v, "mock-deck");
    assert_eq!(current(&mut v), showcase);
    click(&mut v, "studio-addons.studio.column-prev");
    assert_eq!(
        current(&mut v)
            .draft
            .desktop
            .game_page
            .unwrap()
            .inspector_percent,
        39
    );
    click(&mut v, "studio-undo");
    assert_eq!(current(&mut v), showcase);
    click(&mut v, "arrange-preview");
    click(&mut v, "arrange-cinema");
    let before = current(&mut v);
    let first =
        |v: &mut VisualTestContext| current(v).draft.desktop.game_page.unwrap().regions[0].block;
    assert_eq!(first(&mut v), Block::Media);
    let from = v.debug_bounds("arrange-row-0").unwrap().center();
    let to = v.debug_bounds("arrange-row-1").unwrap().center();
    let m = Modifiers::default();
    v.simulate_mouse_down(from, MouseButton::Left, m);
    v.simulate_mouse_move(
        from + gpui_kit::point(px(0.), px(12.)),
        Some(MouseButton::Left),
        m,
    );
    v.run_until_parked();
    v.simulate_mouse_move(to, Some(MouseButton::Left), m);
    v.simulate_mouse_up(to, MouseButton::Left, m);
    v.run_until_parked();
    let dragged = current(&mut v);
    assert_eq!(first(&mut v), Block::Information);
    click(&mut v, "studio-undo");
    assert_eq!(before, current(&mut v));
    click(&mut v, "arrange-cinema");
    v.simulate_keystrokes("right");
    assert_eq!(current(&mut v), dragged);
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Left), cx));
    v.run_until_parked();
    assert_eq!(current(&mut v), before);
    assert!(v.debug_bounds("arrange-home").is_none());
    assert!(v.debug_bounds("studio-tv").is_none());
    assert_eq!(current(&mut v).draft.scope, Scope::Desktop);
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let ready = view.read(cx).ready.as_ref().unwrap();
        let m = ready.file.manifest();
        assert!(m.bigpicture.is_none());
        assert!(m.desktop.as_ref().unwrap().extra.contains_key("game_page"));
    });
    click(&mut v, "share-edit");
    click(&mut v, "share-cancel");
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn studio_composition_undo_and_review_keep_the_installed_profile(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        open(d, Some(tv), true, w, cx)
    });
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    assert_eq!(original.draft.name, "Aurora");

    use crate::host::gamepad;
    click(&mut v, "studio-layout");

    click(&mut v, "scene-option-2-2");
    let compact = current(&mut v);
    assert!(compact.scenes.contains_key("desktop.game"));
    assert!(v.debug_bounds("scene-cover").is_some());
    click(&mut v, "scene-option-0-1");
    assert_eq!(current(&mut v), compact);
    use gpui_kit::MouseButton;
    let from = v.debug_bounds("scene-resize").unwrap().center();
    let to = from - gpui_kit::point(px(54.), px(0.));
    let mods = Modifiers::default();
    v.simulate_mouse_down(from, MouseButton::Left, mods);
    v.simulate_mouse_move(
        from - gpui_kit::point(px(10.), px(0.)),
        Some(MouseButton::Left),
        mods,
    );
    v.run_until_parked();
    assert_eq!(current(&mut v), compact);
    v.simulate_mouse_move(to, Some(MouseButton::Left), mods);
    v.simulate_mouse_up(to, MouseButton::Left, mods);
    v.run_until_parked();
    let resized = current(&mut v);
    assert!(
        resized.scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("cover")
            .unwrap()
            .style
            .width_percent
            .unwrap()
            < 100
    );
    click(&mut v, "studio-undo");
    assert_eq!(current(&mut v), compact);
    click(&mut v, "scene-option-0-0");
    assert_eq!(current(&mut v), compact);
    // Navigate the same tree without pointing at the preview. Select the rail.
    v.simulate_keystrokes("down down down down right enter");
    v.run_until_parked();
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Down), cx));
    v.run_until_parked();
    // The right command stays in column two even at the edge. Held
    // Confirm should move the rail only once, never bounce it back.
    v.simulate_keystrokes("enter enter");
    v.run_until_parked();
    let right = current(&mut v);
    let root = &right.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root;
    assert_eq!(root.children.last().unwrap().id, "rail");
    click(&mut v, "studio-undo");
    assert_eq!(current(&mut v), compact);
    click(&mut v, "studio-redo");
    assert_eq!(current(&mut v), right);
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let file = &view.read(cx).ready.as_ref().unwrap().file;
        let manifest = file.manifest();
        assert_eq!(
            manifest.extra["scenes"]["desktop.game"],
            serde_json::to_value(&right.scenes["desktop.game"]).unwrap()
        );
    });
    click(&mut v, "share-edit");
    click(&mut v, "share-cancel");
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn project_sources_keep_pending_edits_and_check_the_actual_pack(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(false);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        use irori_packs::scenes::Preset;
        let mut source = Design::starter(Preset::Cinema).unwrap();
        source.draft.name = "Not redistributable".into();
        let denied = source.review().unwrap().manifest().clone();
        let mut prefs = b.settings.app().ui.clone();
        prefs.scenes.update("desktop.game", |c| c.layout = true);
        let active = |manifest, cx: &mut App| {
            pack_theme::stage_active_pack(
                Some(pack_theme::LoadedDesktopPack {
                    dir: Default::default(),
                    discovered: Default::default(),
                    parts: None,
                    is_dev: true,
                    manifest,
                }),
                cx,
            );
            let snapshot = desktop_snapshot(&prefs, cx);
            Design::current(snapshot, None).unwrap()
        };
        let (safe, fallback) = active(denied, cx);
        assert_eq!(fallback, Some(Scope::Desktop));
        assert!(safe.scenes.is_empty());
        source.allow_remix = true;
        let (copy, fallback) = active(source.review().unwrap().manifest().clone(), cx);
        assert_eq!(fallback, None);
        assert_eq!(copy.scenes.len(), 1);
        assert!(copy.scenes["desktop.game"].composition.is_some());
        assert!(copy.scenes["desktop.game"].motion.is_none());
        pack_theme::stage_active_pack(None, cx);
        open_design(copy, fallback, true, w, cx)
    });
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let entrance = *gpui_kit::component::dialog::ANIMATION_DURATION;
    v.executor().advance_clock(entrance);
    std::thread::sleep(entrance);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    for (id, preset) in [
        ("studio-new-blank", irori_packs::scenes::Preset::Blank),
        ("studio-new-cinema", irori_packs::scenes::Preset::Cinema),
        ("studio-new-compact", irori_packs::scenes::Preset::Compact),
        ("studio-new-showcase", irori_packs::scenes::Preset::Showcase),
    ] {
        click(&mut v, id);
        settle(&mut v, &view);
        let selected = current(&mut v);
        let expected = Design::starter(preset).unwrap();
        assert_eq!(selected.draft.scope, Scope::Desktop);
        assert_eq!(selected.draft.desktop, expected.draft.desktop);
        assert!(selected.scenes.keys().all(|id| id.starts_with("desktop.")));
        for (id, scene) in expected
            .scenes
            .iter()
            .filter(|(id, _)| id.starts_with("desktop."))
        {
            assert_eq!(selected.scenes.get(id), Some(scene));
        }
    }
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    assert_eq!(current(&mut v).draft.name, "Aurora");
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.name.update(cx, |name, cx| name.set_value("", w, cx))
        })
    });
    click(&mut v, "studio-new-blank");
    settle(&mut v, &view);
    click(&mut v, "studio-no");
    assert_eq!(current(&mut v).draft.name, "Aurora");
    click(&mut v, "studio-current");
    click(&mut v, "studio-yes");
    assert_eq!(current(&mut v), original);
    // Enter Project from the next tab, then keep the same command path
    // for arrows and the gamepad. Never default to a destructive replacement.
    click(&mut v, "studio-desktop");
    click(&mut v, "studio-start");
    v.simulate_keystrokes("down right");
    v.update(|w, cx| {
        w.dispatch_action(Box::new(crate::host::gamepad::Confirm), cx);
    });
    settle(&mut v, &view);
    assert!(
        current(&mut v).scenes["desktop.game"]
            == Design::starter(irori_packs::scenes::Preset::Cinema)
                .unwrap()
                .scenes["desktop.game"],
        "directional controls must select Cinema"
    );
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.name
                .update(cx, |name, cx| name.set_value("Unsaved", w, cx))
        })
    });
    click(&mut v, "studio-start");
    v.simulate_keystrokes("down enter");
    settle(&mut v, &view);
    v.simulate_keystrokes("enter");
    assert_eq!(
        v.update(|_, cx| view.read(cx).name.read(cx).value().to_string()),
        "Unsaved"
    );
    assert!(v.debug_bounds("studio-yes").is_none());
    // A long installed list must not push the current choice below the viewport.
    v.update(|_, cx| {
        view.update(cx, |ed, cx| {
            let items = (0..100)
                .map(|i| {
                    (
                        format!("日本語 · Test theme with an unusually long title {i}"),
                        format!("community.example-{i}"),
                    )
                })
                .collect();
            ed.studio.as_mut().unwrap().browse(items);
            cx.notify();
        })
    });
    v.simulate_keystrokes("left");
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let bounds = v.debug_bounds("studio-copy-99").expect("last theme");
    assert!(bounds.bottom() < px(600.));
    assert!(v.debug_bounds("studio-copy-id").unwrap().bottom() < px(600.));
    assert!(v.debug_bounds("studio-copy-0").is_none());
    click(&mut v, "studio-next");
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(v.debug_bounds("studio-copy-0").is_some());
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[test]
fn mixed_project_opens_as_a_desktop_copy_without_changing_source() {
    use irori_addon_options::Target;
    use irori_packs::scenes::Preset;
    let mut original = Design::starter(Preset::Cinema).unwrap();
    original.draft.name = "Desk".into();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.irori-draft");
    original.save_new(&source).unwrap();
    let mut mixed = Design::load(&source, false).unwrap();
    mixed.controls.insert(Target::Home, "Home".into());
    mixed.controls.insert(Target::GameAccent, "Game".into());
    let copy = desktop_project(mixed);
    assert!(copy.controls.is_empty());
    assert_eq!(copy.draft.scope, Scope::Desktop);
    assert_eq!(copy.draft.desktop, original.draft.desktop);
    assert!(copy.scenes.contains_key("desktop.game"));
    assert!(copy.scenes.keys().all(|id| id.starts_with("desktop.")));
    assert!(copy.save_new(&source).is_err());
    assert_eq!(Design::load(&source, false).unwrap(), original);
    let archive = copy.review().unwrap().build().unwrap();
    assert!(archive.manifest().desktop.is_some());
    assert!(archive.manifest().bigpicture.is_none());
    assert!(
        !archive
            .manifest()
            .supports_surface(irori_packs::PackTarget::Bigpicture)
    );
}

#[gpui_kit::test]
fn closing_studio_releases_vram_image_cache_and_samples(cx: &mut gpui_kit::TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(b.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let sheet_view = v.update(|w, cx| {
        let d = desktop(cx);
        open(d, None, true, w, cx)
    });
    let cache = v.update(|w, cx| {
        let cache = sheet_view.read(cx).image_cache.clone();
        sheet_view.update(cx, |ed, cx| ed.toggle_market(w, cx));
        cache
    });
    for _ in 0..2 {
        v.run_until_parked();
        v.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    }
    v.update(|w, cx| {
        assert!(cx.has_global::<studio::art::Samples>());
        w.close_dialog(cx);
    });
    drop(sheet_view);
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    v.run_until_parked();
    v.update(|_, cx| {
        assert!(
            cache.read(cx).is_empty(),
            "Studio modal image_cache must release all textures on close"
        );
        assert!(
            !cx.has_global::<studio::art::Samples>(),
            "Studio Samples global must be retired on close"
        );
    });
}
