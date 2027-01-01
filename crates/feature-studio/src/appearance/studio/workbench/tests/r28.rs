use super::*;
use crate::appearance::tests::{click, settle};
use std::sync::Arc;

#[test]
fn project_sequence_is_atomic_scoped_and_respects_motion_guards() {
    let d = Design::starter(Preset::Showcase).unwrap();
    let op = flow::ProjectEdit::Sequence(true);
    let mut next = op.clone().apply(&d, "desktop.game", "cover").unwrap();
    let before = next.clone();
    assert_ne!(d, next);
    assert_eq!(next.scenes["screen.home"], d.scenes["screen.home"]);
    assert_eq!(
        next.scenes["desktop.settings"],
        d.scenes["desktop.settings"]
    );
    assert_eq!(next, op.apply(&next, "desktop.game", "cover").unwrap());
    let rules = &next.scenes["desktop.stats"].motion.as_ref().unwrap().rules;
    assert_eq!(rules.iter().filter(|r| r.event == Event::Page).count(), 2);
    assert!(rules.iter().any(|r| r.delay_ms == 24));
    let doc = next.scenes["desktop.game"].prepare("desktop.game").unwrap();
    let choice = crate::host::settings::SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    let mut safe = scenes::motion::Safety::default();
    assert_eq!(doc.shared_duration(&choice, safe), Some(200));
    safe.reduced = true;
    assert_eq!(doc.shared_duration(&choice, safe), None);
    flow::sequence(&mut next, true, false).unwrap();
    assert_ne!(before.scenes["screen.launch"], next.scenes["screen.launch"]);
    assert_eq!(before.scenes["desktop.game"], next.scenes["desktop.game"]);
    let mut history = Session::new(d.clone());
    history.change(|v| *v = before);
    assert!(history.step(false));
    assert_eq!(&d, history.current());
}

#[test]
fn cross_screen_cards_preserve_native_content_and_credits_after_reopen() {
    let mut d = Design::starter(Preset::Cinema).unwrap();
    let src = "desktop.stats";
    let dest = "desktop.downloads";
    let (linked, _) = d.scenes[src]
        .edited(
            src,
            "information",
            Edit::Link {
                name: "Pulse".into(),
                license: "Project".into(),
                credits: "Mira".into(),
            },
        )
        .unwrap();
    d.scenes_mut().insert(src.into(), linked);
    let op = flow::ProjectEdit::Component(src.into(), "card".into());
    let mut next = op.clone().apply(&d, dest, "rows").unwrap();
    assert!(op.clone().apply(&d, dest, "root").is_err());
    assert_eq!(d.scenes[src], next.scenes[src]);
    next = op.apply(&next, dest, "information").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("card.irori-draft");
    next.save_new(&file).unwrap();
    let loaded = Design::load(&file, true).unwrap();
    let doc = loaded.scenes[dest].composition.as_ref().unwrap();
    assert_eq!(doc.components["part-1"].credits, "Mira");
    assert_eq!(doc.components["part-1"].license, "Project");
    let root = loaded.scenes[dest].prepare(dest).unwrap().root.unwrap();
    assert_eq!(root.find("rows").unwrap().kind, Kind::Rows);
    assert_eq!(root.find("information").unwrap().kind, Kind::Information);
}

#[gpui_kit::test]
fn focus_guides_nudge_and_return_keep_the_profile(cx: &mut TestAppContext) {
    let (mut v, view, backend) = orion::layout_player(cx);
    let prefs = backend.settings.app().ui.clone();
    let before = v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.invoke(Action::Start(Preset::Blank), w, cx);
            ed.invoke(Action::Pick("title".into()), w, cx);
            ed.invoke(Action::Change(Edit::Wrap(Kind::Stack)), w, cx);
            ed.invoke(Action::Pick("title".into()), w, cx);
            ed.invoke(Action::Pane(Pane::Design), w, cx);
            ed.session.current().clone()
        })
    });
    click(&mut v, "canvas-focus");
    v.simulate_keystrokes("g alt-right");
    v.update(|_, cx| {
        let ed = view.read(cx);
        let ws = &ed.studio.as_ref().unwrap().work;
        assert!(ws.guides && ws.expanded);
        assert_ne!(&before, ed.session.current());
    });
    v.simulate_keystrokes("ctrl-z");
    v.update(|w, cx| w.dispatch_action(Box::new(crate::host::gamepad::Back), cx));
    v.run_until_parked();
    v.update(|_, cx| {
        let ed = view.read(cx);
        assert!(!ed.studio.as_ref().unwrap().work.expanded);
        assert_eq!(&before, ed.session.current());
    });
    assert_eq!(prefs, backend.settings.app().ui);
}

#[gpui_kit::test]
fn gallery_and_opt_in_preview_exclude_hidden_games_and_leave_no_export_trace(
    cx: &mut TestAppContext,
) {
    let (mut v, view, backend) = orion::layout_player(cx);
    let prefs = backend.settings.app().ui.clone();
    v.update(|w, cx| {
        crate::host::models(cx)
            .library
            .clone()
            .update(cx, |lib, _| {
                let mut snapshot = irori_services::LibrarySnapshot::default();
                for n in 0..16 {
                    let game = crate::host::GameInfo {
                        title: format!("LocalPrivate{n}"),
                        app_name: format!("private{n}"),
                        runner: Some(crate::host::Runner::Steam),
                        ..Default::default()
                    };
                    if n == 0 {
                        Arc::make_mut(&mut lib.user).hidden.insert(game.id().key());
                    }
                    snapshot.games.push(Arc::new(game));
                }
                lib.snapshot = Arc::new(snapshot);
            });
        view.update(cx, |ed, cx| ed.change_page(Page::Looks, w, cx))
    });
    click(&mut v, "look-gallery");
    click(&mut v, "market-theme-0");
    settle(&mut v, &view);
    let original = v.update(|_, cx| view.read(cx).session.current().clone());
    assert_eq!(original.draft.name, "Irori Brasa");
    click(&mut v, "studio-try");
    let current = |v: &mut VisualTestContext| {
        v.update(|_, cx| {
            view.read(cx)
                .studio
                .as_ref()
                .unwrap()
                .work
                .local
                .game(0)
                .map(|g| g.title.clone())
        })
    };
    assert!(current(&mut v).is_none());
    click(&mut v, "studio-live");
    assert_eq!(current(&mut v).as_deref(), Some("LocalPrivate1"));
    click(&mut v, "studio-previous");
    assert_eq!(current(&mut v).as_deref(), Some("LocalPrivate11"));
    click(&mut v, "studio-next");
    assert_eq!(current(&mut v).as_deref(), Some("LocalPrivate1"));
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("preview.irori-draft");
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            assert_eq!(ed.session.current(), &original);
            ed.session.current().save_new(&file).unwrap();
            ed.try_now(false, w, cx);
        })
    });
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("LocalPrivate")
    );
    assert!(current(&mut v).is_none());
    assert_eq!(backend.settings.app().ui, prefs);
}

#[gpui_kit::test]
fn gallery_cancel_keeps_in_progress_work_and_history(cx: &mut TestAppContext) {
    let (mut v, view, _) = orion::layout_player(cx);
    let d = v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.invoke(Action::Start(Preset::Compact), w, cx);
            ed.change_page(Page::Looks, w, cx);
            assert!(ed.session.can_step(false));
            ed.session.current().clone()
        })
    });
    click(&mut v, "look-gallery");
    assert!(v.debug_bounds("studio-try").is_none());
    v.simulate_keystrokes("right enter");
    settle(&mut v, &view);
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            assert!(ed.studio.as_ref().unwrap().pending.is_some());
            ed.pick_project(super::super::super::projects::Pick::Cancel, w, cx);
            assert_eq!(ed.session.current(), &d);
            assert!(ed.session.can_step(false));
        })
    });
}

#[gpui_kit::test]
fn both_native_sections_reorder_with_keyboard_and_undo(cx: &mut TestAppContext) {
    let (mut v, view, _) = orion::layout_player(cx);
    for id in [
        "desktop.stats",
        "desktop.downloads",
        "desktop.emulators",
        "desktop.wine-prefix",
    ] {
        let before = v.update(|w, cx| {
            view.update(cx, |ed, cx| {
                let surface = available(ed.session.current().draft.scope, cx)
                    .into_iter()
                    .find(|s| s.id == id)
                    .unwrap();
                ed.invoke(Action::Screen(surface), w, cx);
                ed.invoke(Action::Start(Preset::Compact), w, cx);
                ed.invoke(Action::Pick("rows".into()), w, cx);
                ed.invoke(Action::Pane(Pane::Design), w, cx);
                ed.session.current().clone()
            })
        });
        v.simulate_keystrokes("alt-up");
        v.update(|_, cx| {
            let ed = view.read(cx);
            assert_eq!(
                ed.session.current().scenes[id]
                    .composition
                    .as_ref()
                    .unwrap()
                    .root
                    .children
                    .first()
                    .unwrap()
                    .kind,
                Kind::Rows
            );
        });
        v.simulate_keystrokes("ctrl-z");
        v.update(|_, cx| assert_eq!(view.read(cx).session.current(), &before));
    }
}

#[gpui_kit::test]
fn community_pages_reuse_the_gallery_and_preserve_an_unsaved_document(cx: &mut TestAppContext) {
    let (mut v, view, backend) = orion::layout_player(cx);
    let snapshot = backend.settings.app().ui.clone();
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            ed.invoke(Action::Start(Preset::Compact), w, cx);
            let before = ed.session.current().clone();
            ed.change_page(Page::Looks, w, cx);
            ed.toggle_market(w, cx);
            let items = (0..4)
                .map(|i| (format!("Demo {i}"), market::edition(i % 3).unwrap()))
                .collect();
            ed.studio.as_mut().unwrap().look.local_gallery =
                Some(Box::new(irori_packs::share::studio::LocalGallery {
                    items,
                    ..Default::default()
                }));
            for (key, pos) in [
                ("pageup", 9),
                ("pagedown", 0),
                ("pagedown", 3),
                ("pagedown", 6),
                ("pagedown", 9),
                ("right", 10),
            ] {
                assert!(ed.market_key(key, w, cx));
                assert_eq!(ed.studio.as_ref().unwrap().look.cursor, Some((0, pos)));
            }
            ed.market_key("enter", w, cx);
            assert!(ed.studio.as_ref().unwrap().pending.is_some());
            assert_eq!(ed.session.current(), &before);
        })
    });
    assert_eq!(snapshot, backend.settings.app().ui);
}
