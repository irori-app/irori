//! Exercise the same destination picker, inspector and preview as the editor.
//! The offline catalog substitutes for feature init so this test never depends
//! on a sibling feature or a second list of editable screens.
use super::*;
use crate::tests::{SceneHost, ensure_test_paths};
use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions, component::Root, px, size};
use irori_packs::surfaces::{EDITABLE, Policy};

#[gpui_kit::test]
fn every_registered_preview_renders_and_restores_with_no_profile_write(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = backend.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(backend.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            let view = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let desktop = desktop(cx);
        let screen = Screen::new(desktop.seed.clone());
        let view = open(desktop, Some(screen), true, w, cx);
        view.update(cx, |ed, cx| ed.change_page(Page::Layout, w, cx));
        view
    });
    let list: Vec<_> = EDITABLE
        .iter()
        .filter(|(id, _)| id.starts_with("desktop."))
        .map(|&(id, t)| Surface {
            id,
            policy: Policy::Editable(t),
        })
        .collect();
    assert!(!list.is_empty());
    for &surface in &list {
        let id = surface.id;
        let template = surface.template().unwrap();
        let scene = Preset::Compact.scene(template);
        v.update(|_, cx| {
            view.update(cx, |ed, cx| {
                ed.session.change(|d| {
                    d.scenes_mut().insert(id.to_owned(), scene);
                });
                let s = ed.studio.as_mut().unwrap();
                let ws = &mut s.work;
                ws.surface = Some(surface);
                ws.selected.clear();
                ws.destinations = true;
                ws.load_screens(
                    ed.session.original(),
                    ed.session.current(),
                    s.width,
                    list.clone(),
                    cx,
                );
                assert_eq!(ws.surface, Some(surface));
                let mut picker = ws.rows.iter().flatten().filter(|b| b.error.is_none());
                assert!(
                    picker.any(
                        |b| matches!(b.action,Action::Screen(screen) if screen==surface)
                            && b.active
                    ),
                    "{id}: missing selected destination"
                );
                ws.destinations = false;
                ws.load_screens(
                    ed.session.original(),
                    ed.session.current(),
                    s.width,
                    list.clone(),
                    cx,
                );
                let available = || {
                    ws.rows
                        .iter()
                        .flatten()
                        .filter(|b| b.error.is_none() && !b.label.is_empty())
                };
                assert!(
                    available().any(|b| matches!(b.action, Action::Restore)),
                    "{id}: missing reset"
                );
                assert!(
                    available().any(|b| matches!(b.action, Action::Change(_))),
                    "{id}: missing inspector"
                );
                assert!(ws.prepared.is_some(), "{id}: missing sample");
                cx.notify();
            })
        });
        for (width, height) in [
            (960, 600),
            (1280, 800),
            (1920, 1080),
            (2520, 1080),
            (2560, 720),
        ] {
            v.simulate_resize(size(px(width as f32), px(height as f32)));
            for zoom in [100, 150, 200] {
                v.update(|w, cx| {
                    view.update(cx, |ed, cx| {
                        let s = ed.studio.as_mut().unwrap();
                        s.width = width;
                        s.work.zoom = zoom;
                        s.work.advanced = zoom == 150;
                        if let Some(rail) = template.rail() {
                            s.work.selected = rail.block.id().to_owned();
                        }
                        s.work.light = zoom == 150;
                        s.work.sample = if zoom == 200 {
                            Sample::Long
                        } else {
                            Sample::Normal
                        };
                        s.work.load_screens(
                            ed.session.original(),
                            ed.session.current(),
                            width,
                            list.clone(),
                            cx,
                        );
                        cx.notify();
                    });
                    w.refresh();
                    w.draw(cx).clear(cx);
                });
                let root = v
                    .debug_bounds("scene-root")
                    .unwrap_or_else(|| panic!("{id} {width}@{zoom}: preview missing"));
                assert!(
                    root.size.width > px(0.)
                        && root.size.height > px(0.)
                        && root.origin.x >= px(-1.)
                        && root.origin.x + root.size.width <= px(width as f32 + 1.),
                    "{id} {width}@{zoom}: {root:?}"
                );
                if template == irori_packs::surfaces::Template::Achievement {
                    let icon = v
                        .debug_bounds("scene-artwork")
                        .expect("notification artwork");
                    let text = v.debug_bounds("scene-notice").expect("notification label");
                    let unit = icon.size.width * (1. / 3.);
                    assert!(
                        (icon.left() - root.left() - unit).abs() <= px(1.),
                        "{id} notice.inset {width}@{zoom} {icon:?} {root:?}"
                    );
                    assert!(
                        (text.left() - icon.right() - unit * 0.25).abs() <= px(1.),
                        "{id} gap {width}@{zoom} {icon:?} {text:?}"
                    );
                    assert!((text.right() + unit - root.right()).abs() <= px(1.));
                    assert!(text.size.width >= unit * 2.);
                }
                if let Some(rail) = template.rail() {
                    let selector = match rail.block {
                        Kind::Links => "scene-links",
                        Kind::Groups => "scene-groups",
                        _ => panic!("{id}: missing rail fixture for {:?}", rail.block),
                    };
                    let region = v
                        .debug_bounds(selector)
                        .unwrap_or_else(|| panic!("{id}: {selector} missing"));
                    let rem = v.update(|w, cx| {
                        let design = view.read(cx).session.current();
                        let big = scenes::target(id) == PackTarget::Bigpicture;
                        crate::host::theme::preview_rem(big, design.draft.desktop.typography, cx)
                            .unwrap_or_else(|| w.rem_size().into())
                    });
                    let usable = samples::viewport(width, zoom, rem).usable_rem();
                    let expected =
                        root.size.width * (rail.width(Style::default(), usable) / usable);
                    assert!(
                        (region.size.width - expected).abs() <= px(1.5),
                        "{id} {width}@{zoom}: expected {expected:?}, rendered {region:?}"
                    );
                    // Check drawn coordinates, independently of the plan.
                    // The Compact fixture sets a 0.25 rem gap on each rail.
                    let (first, second, inset) = if rail == scenes::Rail::MENU {
                        (
                            "studio-rail-bigpicture.tab.home",
                            "studio-rail-bigpicture.tab.library",
                            1.0625,
                        )
                    } else if rail.block == Kind::Groups {
                        (
                            "studio-rail-settings.sidebar.preferences",
                            "studio-rail-settings.sidebar.setup",
                            0.,
                        )
                    } else {
                        (
                            "studio-rail-shell.nav.library",
                            "studio-rail-shell.nav.downloads",
                            0.,
                        )
                    };
                    let a = v.debug_bounds(first).expect("first row");
                    let b = v.debug_bounds(second).expect("second row");
                    let unit = root.size.width * (1. / usable);
                    assert!(
                        (b.top() - a.bottom() - unit * 0.25).abs() <= px(1.),
                        "{id} gap {width}@{zoom} {a:?} {b:?} {unit:?}"
                    );
                    assert!(
                        (a.left() - region.left() - unit * inset).abs() <= px(1.),
                        "{id} inset {width}@{zoom} {a:?} {region:?} {unit:?}"
                    );
                    if zoom == 150 && root.size.width - region.size.width > px(32.) {
                        let grip = v.debug_bounds("scene-resize").expect("rail drag target");
                        assert!(
                            grip.origin.x >= region.origin.x + region.size.width,
                            "{id} {width}: resize handle obscures the rail"
                        );
                        assert!(
                            grip.origin.x + grip.size.width <= root.origin.x + root.size.width,
                            "{id} {width}: drag target outside the preview"
                        );
                    }
                    if rail.block == Kind::Links {
                        let shortcuts = v.debug_bounds("scene-shortcuts").expect("shortcut group");
                        assert!(
                            (shortcuts.size.width - region.size.width).abs() <= px(1.5),
                            "{id} {width}@{zoom}: shortcuts outside the rail"
                        );
                    }
                }
                assert!(
                    v.debug_bounds("scene-option-0-0").is_some(),
                    "{id}: no editor controls"
                );
            }
        }
        v.update(|w, cx| {
            view.update(cx, |ed, cx| {
                ed.invoke(Action::Restore, w, cx);
                assert!(
                    !ed.session.current().scenes.contains_key(id),
                    "{id} failed to reset"
                );
            })
        });
    }
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

mod orion;
mod r28;

#[gpui_kit::test]
fn comparison_uses_the_project_origin_and_live_scenes(cx: &mut TestAppContext) {
    use crate::appearance::tests::{click, settle};
    use crate::host::gamepad;
    let (mut v, view, backend) = orion::layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    v.simulate_resize(size(px(960.), px(600.)));
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            let design = Design::starter(Preset::Compact).unwrap();
            ed.session = Session::new(design);
            ed.change_page(Page::Layout, w, cx);
            assert_eq!(
                ed.studio.as_ref().unwrap().work.surface.unwrap().id,
                "desktop.game"
            );
            ed.invoke(Action::Start(Preset::Cinema), w, cx);
            ed.invoke(Action::Original, w, cx);
            let source = &ed.studio.as_ref().unwrap().work.source;
            assert!(
                source.is_some(),
                "Original must come from Compact, not the active profile"
            );
            let root = source.as_ref().unwrap().doc.root.as_ref().unwrap();
            assert!(root.find("cover").is_some() && root.find("banner").is_none());
        })
    });
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(v.debug_bounds("scene-cover").is_some());
    assert!(v.debug_bounds("scene-banner").is_none());
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.change_page(Page::Compare, w, cx);
        })
    });
    crate::appearance::tests::settle(&mut v, &view);
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(v.debug_bounds("before-cover").is_some());
    assert!(v.debug_bounds("before-banner").is_none());
    assert!(v.debug_bounds("after-banner").is_some());
    let original = v.debug_bounds("before-cover").unwrap();
    let after = v.debug_bounds("after-banner").unwrap();
    assert!(original.right() < after.left());
    assert!(after.right() <= px(960.));
    let project = v.update(|_, cx| view.read(cx).session.current().clone());
    let scrolls = v.update(|_, cx| {
        view.read(cx)
            .studio
            .as_ref()
            .unwrap()
            .comparison
            .as_ref()
            .unwrap()
            .scrolls
            .clone()
    });
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Down), cx));
    v.run_until_parked();
    assert!(scrolls.iter().any(|sc| sc.offset().y < px(0.)));
    v.simulate_keystrokes("up");
    assert!(scrolls.iter().all(|sc| sc.offset().y == px(0.)));
    click(&mut v, "compare-next");
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Left), cx));
    v.run_until_parked();
    assert!(v.debug_bounds("after-banner").is_some());
    v.simulate_keystrokes("ctrl-z");
    assert!(v.debug_bounds("after-banner").is_none());
    assert!(v.debug_bounds("after-cover").is_some());
    v.simulate_keystrokes("ctrl-y");
    assert!(v.debug_bounds("after-banner").is_some());
    click(&mut v, "studio-prev-desktop");
    settle(&mut v, &view);
    v.update(|_, cx| assert!(view.read(cx).studio.as_ref().unwrap().images.is_some()));
    click(&mut v, "studio-layout");
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            assert!(ed.studio.as_ref().unwrap().comparison.is_none());
            assert_eq!(ed.session.current(), &project);
            ed.invoke(Action::Restore, w, cx);
            ed.change_page(Page::Compare, w, cx);
        })
    });
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(v.debug_bounds("before-cover").is_some());
    assert!(v.debug_bounds("after-cover").is_none());
    assert!(v.debug_bounds("after-banner").is_none());
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn comparison_reuses_only_unchanged_samples(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = orion::layout_player(cx);
    v.simulate_resize(size(px(960.), px(600.)));
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.session = Session::new(Design::starter(Preset::Compact).unwrap());
            ed.change_page(Page::Layout, w, cx);
            ed.invoke(Action::Start(Preset::Cinema), w, cx);
            ed.change_page(Page::Compare, w, cx);
        })
    });
    crate::appearance::tests::settle(&mut v, &view);
    let draw = |v: &mut VisualTestContext| v.update(|w, cx| w.draw(cx).clear(cx));
    let state = |v: &mut VisualTestContext| {
        v.update(|_, cx| {
            view.read(cx)
                .studio
                .as_ref()
                .unwrap()
                .comparison
                .as_ref()
                .unwrap()
                .sample_state(cx)
        })
    };
    for _ in 0..3 {
        draw(&mut v);
    }
    let (initial, alive) = state(&mut v);
    assert!(initial > 0);
    for _ in 0..5 {
        draw(&mut v);
    }
    assert_eq!(initial, state(&mut v).0);
    v.simulate_keystrokes("down");
    draw(&mut v);
    let scrolled = state(&mut v).0;
    assert!(scrolled > initial);
    v.simulate_resize(size(px(1440.), px(900.)));
    draw(&mut v);
    let resized = state(&mut v).0;
    assert!(resized > scrolled);
    v.update(|_, cx| {
        let settings = crate::host::models(cx).settings.clone();
        settings.update(cx, |_, cx| cx.notify());
    });
    draw(&mut v);
    assert!(state(&mut v).0 > resized);
    v.simulate_keystrokes("ctrl-z");
    draw(&mut v);
    assert!(!alive(), "the old scene must be released after undo");
    let (_, alive) = state(&mut v);
    v.update(|w, cx| view.update(cx, |ed, cx| ed.change_page(Page::Layout, w, cx)));
    v.run_until_parked();
    draw(&mut v);
    assert!(!alive(), "leaving Compare should release both scenes");
}

#[gpui_kit::test]
fn project_release_steps_reach_the_reviewed_archive(cx: &mut TestAppContext) {
    use crate::appearance::tests::{click, settle};
    let (mut v, view, backend) = orion::layout_player(cx);
    v.simulate_resize(size(px(960.), px(600.)));
    let slots = backend.settings.app().ui.pack_slots.clone();
    let version = |v: &mut VisualTestContext| {
        v.update(|_, cx| {
            view.read(cx)
                .session
                .current()
                .pack_version()
                .unwrap()
                .to_string()
        })
    };
    click(&mut v, "studio-start");
    assert_eq!(version(&mut v), "0.1.0");
    for (width, height, rem) in [
        (1440., 900., 24.),
        (1920., 1080., 32.),
        (1280., 800., 16.),
        (960., 600., 16.),
    ] {
        v.simulate_resize(size(px(width), px(height)));
        v.update(|w, cx| {
            w.set_rem_size(px(rem));
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let min_height = v.update(|w, _| w.rem_size() * 2.);
        for id in [
            "studio-patch",
            "studio-minor",
            "studio-major",
            "studio-template",
            "studio-files",
        ] {
            let b = v.debug_bounds(id).unwrap();
            assert!(
                b.size.height >= min_height && b.right() <= px(width) && b.bottom() <= px(height),
                "{id} {b:?} expected at least {min_height:?}"
            );
        }
    }
    v.simulate_keystrokes("pagedown");
    v.update(|w, cx| w.dispatch_action(Box::new(crate::host::gamepad::Confirm), cx));
    v.run_until_parked();
    assert_eq!(version(&mut v), "0.1.1");
    v.simulate_keystrokes("right enter");
    assert_eq!(version(&mut v), "0.2.0");
    click(&mut v, "studio-major");
    assert_eq!(version(&mut v), "1.0.0");
    v.simulate_keystrokes("ctrl-z");
    assert_eq!(version(&mut v), "0.2.0");
    v.simulate_keystrokes("enter");
    assert_eq!(
        version(&mut v),
        "1.0.0",
        "undo should keep the major button selected"
    );
    v.simulate_keystrokes("ctrl-z");
    click(&mut v, "studio-redo");
    assert_eq!(version(&mut v), "1.0.0");
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let result = view.read(cx).ready.as_ref().unwrap();
        assert_eq!(result.file.manifest().version, "1.0.0");
        assert_eq!(result.file.manifest(), result.review.manifest());
    });
    click(&mut v, "share-check");
    settle(&mut v, &view);
    click(&mut v, "studio-release");
    v.update(|w, cx| view.update(cx, |ed, cx| ed.fill_release(w, cx)));
    click(&mut v, "release-review");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).packet_matches()));
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn project_commands_keep_their_targets_after_ordinary_draws(cx: &mut TestAppContext) {
    use crate::appearance::tests::settle;
    use gpui_kit::Modifiers;
    let (mut v, view, backend) = orion::layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    v.simulate_resize(size(px(960.), px(600.)));
    v.update(|w, cx| view.update(cx, |ed, cx| ed.change_page(Page::Start, w, cx)));
    let after_draws = |v: &mut VisualTestContext, id: &'static str| {
        v.run_until_parked();
        let mut bounds = None;
        for _ in 0..5 {
            v.update(|w, cx| {
                w.draw(cx).clear(cx);
                if w.is_a11y_active() {
                    let tree = w.debug_a11y_tree_json().unwrap();
                    assert!(tree.contains(id), "missing accessible button {id}");
                }
            });
            let current = v.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
            if let Some(old) = bounds {
                assert_eq!(current, old, "{id} moved on an unchanged frame");
            }
            bounds = Some(current);
        }
        bounds.unwrap().center()
    };
    let press = |v: &mut VisualTestContext, id: &'static str| {
        let position = after_draws(v, id);
        v.simulate_click(position, Modifiers::default());
        settle(v, &view);
    };
    press(&mut v, "studio-files");
    assert!(v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().restore_media));
    press(&mut v, "studio-minor");
    let version = |v: &mut VisualTestContext| {
        v.update(|_, cx| {
            view.read(cx)
                .session
                .current()
                .pack_version()
                .unwrap()
                .to_string()
        })
    };
    assert_eq!(version(&mut v), "0.2.0");
    // The copy chooser inserts a row above Open and the release controls.
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            let state = ed.studio.as_mut().unwrap();
            state.browse(
                (0..100)
                    .map(|i| (format!("Theme {i}"), format!("test.theme-{i}")))
                    .collect(),
            );
            state.focus.focus(w, cx);
            cx.notify();
        })
    });
    press(&mut v, "studio-previous");
    after_draws(&mut v, "studio-copy-99");
    assert!(v.debug_bounds("studio-copy-0").is_none());
    press(&mut v, "studio-patch");
    assert_eq!(version(&mut v), "0.2.1");
    press(&mut v, "studio-new-blank");
    after_draws(&mut v, "studio-no");
    assert!(v.debug_bounds("studio-patch").is_none());
    v.update(|w, cx| w.dispatch_action(Box::new(crate::host::gamepad::Confirm), cx));
    after_draws(&mut v, "studio-patch");
    assert_eq!(version(&mut v), "0.2.1");
    press(&mut v, "studio-layout");
    assert!(v.debug_bounds("studio-patch").is_none());
    press(&mut v, "studio-start");
    after_draws(&mut v, "studio-files");
    assert!(v.debug_bounds("studio-copy-99").is_none());
    assert!(!v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().restore_media));
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn layout_commands_reuse_only_unchanged_controls(cx: &mut TestAppContext) {
    use super::super::row::RENDERS;
    use gpui_kit::Modifiers;
    let (mut v, view, backend) = orion::layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.session = Session::new(Design::starter(Preset::Compact).unwrap());
            ed.change_page(Page::Layout, w, cx);
        })
    });
    let design =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let initial = design(&mut v);
    let draw = |v: &mut VisualTestContext| {
        v.update(|w, cx| {
            w.draw(cx).clear(cx);
            let accessible = w.is_a11y_active();
            if accessible {
                let tree = w.debug_a11y_tree_json().unwrap();
                for id in [
                    "studio-layout",
                    "studio-undo",
                    "scene-option-0-1",
                    "scene-option-2-1",
                ] {
                    assert!(tree.contains(id), "missing accessible control {id}");
                }
            }
            (RENDERS.get(), accessible)
        })
    };
    let press = |v: &mut VisualTestContext, id: &'static str| {
        v.run_until_parked();
        for _ in 0..3 {
            draw(v);
        }
        let (before, accessible) = draw(v);
        let pos = v.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        for _ in 0..4 {
            draw(v);
        }
        assert_eq!(v.debug_bounds(id), Some(pos), "moved {id}");
        if accessible {
            assert!(RENDERS.get() > before);
        } else {
            assert_eq!(RENDERS.get(), before);
        }
        v.simulate_click(pos.center(), Modifiers::default());
        v.run_until_parked();
    };
    press(&mut v, "scene-option-2-0");
    assert_eq!(design(&mut v), initial);
    press(&mut v, "scene-option-2-2");
    let cinema = design(&mut v);
    assert_ne!(initial, cinema);
    press(&mut v, "studio-undo");
    assert_eq!(design(&mut v), initial);
    press(&mut v, "studio-redo");
    assert_eq!(design(&mut v), cinema);
    for (width, height) in [(960., 600.), (1440., 900.)] {
        v.simulate_resize(size(px(width), px(height)));
        press(&mut v, "scene-option-0-1");
        assert!(v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().work.advanced));
        press(&mut v, "scene-option-0-0");
        assert!(!v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().work.advanced));
    }
    press(&mut v, "studio-compare");
    assert!(v.debug_bounds("scene-option-0-0").is_none());
    assert_eq!(design(&mut v), cinema);
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn public_review_selects_the_caption_and_only_edits_on_confirmation(cx: &mut TestAppContext) {
    use crate::appearance::tests::click;
    use irori_packs::surfaces::Template;
    let (mut v, view, backend) = orion::layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut scene = Preset::Blank.scene(Template::Game);
    let root = &mut scene.composition.as_mut().unwrap().root;
    let mut tag = Node::new("label", Kind::Layer);
    tag.caption = Some("76561190000000000".into());
    let title = root.children.remove(0);
    root.children
        .insert(0, Node::group("stack", Kind::Stack, vec![title, tag]));
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.session.change(|d| {
                d.scenes_mut().insert("desktop.game".into(), scene.clone());
            });
            ed.change_page(Page::Start, w, cx);
            ed.build(w, cx);
            let state = ed.studio.as_ref().unwrap();
            assert!(state.pane == Page::Layout);
            assert_eq!(state.work.selected, "label");
            assert!(state.work.form.is_some());
            assert!(ed.ready.is_none());
        })
    });
    click(&mut v, "scene-cancel");
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            assert_eq!(ed.session.current().scenes["desktop.game"], scene);
            ed.build(w, cx);
        })
    });
    v.run_until_parked();
    v.simulate_keystrokes("s a f e");
    click(&mut v, "scene-save");
    v.update(|_, cx| {
        view.update(cx, |ed, _| {
            let design = ed.session.current();
            let root = &design.scenes["desktop.game"]
                .composition
                .as_ref()
                .unwrap()
                .root;
            assert_eq!(root.find("label").unwrap().caption.as_deref(), Some("safe"));
            assert!(design.review().is_ok());
            assert!(ed.session.step(false));
            assert!(ed.session.current().review().is_err());
        })
    });
    assert_eq!(backend.settings.app().ui.pack_slots, before);
}

#[gpui_kit::test]
fn visual_gallery_try_undo_and_return_are_private(cx: &mut TestAppContext) {
    use crate::appearance::tests::click;
    let (mut v, view, b) = orion::layout_player(cx);
    let before = b.settings.app().ui.clone();
    let draft =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let initial = draft(&mut v);
    click(&mut v, "studio-looks");
    click(&mut v, "look-tile-0-1");
    let lake = draft(&mut v);
    assert_ne!(initial, lake);
    assert_eq!(lake.draft.scope, Scope::Desktop);
    assert_eq!(lake.draft.screen, initial.draft.screen);
    // The wide resource rail has two columns. From Lake, pass the second
    // palette row to reach Cinema directly below it.
    v.simulate_keystrokes("down down enter");
    let cinema = draft(&mut v);
    assert_ne!(lake, cinema);
    assert_eq!(lake.draft.desktop.seed, cinema.draft.desktop.seed);
    click(&mut v, "studio-try");
    click(&mut v, "look-original");
    assert!(v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().work.original));
    assert!(v.debug_bounds("scene-resize").is_none());
    click(&mut v, "look-new");
    v.simulate_keystrokes("escape");
    assert!(
        v.update(|w, cx| w.has_active_dialog(cx) && !view.read(cx).studio.as_ref().unwrap().trying)
    );
    assert_eq!(cinema, draft(&mut v));
    click(&mut v, "studio-undo");
    assert_eq!(lake, draft(&mut v));
    click(&mut v, "studio-undo");
    assert_eq!(initial, draft(&mut v));
    assert_eq!(b.settings.app().ui, before);
}

#[gpui_kit::test]
fn visual_motion_samples_are_temporary_and_obey_reduced_motion(cx: &mut TestAppContext) {
    let (mut v, view, _) = orion::layout_player(cx);
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.invoke(Action::Start(Preset::Compact), w, cx);
            ed.invoke(Action::Pick("cover".into()), w, cx);
            ed.invoke(Action::Pane(Pane::Motion), w, cx);
            ed.invoke(Action::Event(Event::Page), w, cx);
            let previous = ed.session.current().clone();
            let ws = &ed.studio.as_ref().unwrap().work;
            let pos = ws
                .rows
                .iter()
                .enumerate()
                .find_map(|(r, row)| {
                    row.iter()
                        .position(|b| {
                            matches!(
                                b.art,
                                Some(gallery::Art::Effect(scenes::motion::Effect::Fade))
                            )
                        })
                        .map(|c| (r, c))
                })
                .unwrap();
            ws.audition_tile(Some(pos), w, cx);
            assert!(!ws.demo.clear());
            cx.set_reduce_motion(false);
            ws.audition_tile(Some(pos), w, cx);
            assert!(ws.demo.frame(pos.0, w, cx).is_some());
            cx.set_reduce_motion(true);
            assert!(ws.demo.frame(pos.0, w, cx).is_none());
            assert!(!ws.demo.clear());
            assert_eq!(*ed.session.current(), previous);
        })
    });
}

#[test]
fn bundled_designs_ship_only_desktop_scenes() {
    for i in 0..market::EDITIONS.len() {
        let d = market::edition(i).unwrap();
        assert_eq!(d.draft.scope, Scope::Desktop);
        assert!(d.scenes.keys().all(|id| id.starts_with("desktop.")));
        assert!(d.review().unwrap().manifest().bigpicture.is_none());
    }
}

#[test]
fn desktop_gallery_has_five_distinct_game_pages_and_matching_presentations() {
    let mut pages = std::collections::HashSet::new();
    for (slot, name) in ["console", "cinema", "minimal", "arcade", "dashboard"]
        .iter()
        .enumerate()
    {
        let design = market::edition(slot + 3).unwrap();
        let panel = design.scenes["desktop.library"].widgets.as_ref().unwrap();
        assert_eq!(
            serde_json::to_value(panel.desk.presentation()).unwrap(),
            *name
        );
        let game = serde_json::to_string(&design.scenes["desktop.game"]).unwrap();
        assert!(game.contains(r#""kind":"extensions""#));
        assert!(pages.insert(game));
    }
}
