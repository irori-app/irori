use super::*;
use crate::controller_map::tests::open_host;
use gpui_kit::TestAppContext;
use irori_core::Runner;
use std::time::{Duration, Instant};

#[test]
fn draft_edits_stay_valid_and_undo_restores_threshold_and_direction() {
    let mut draft = Draft::new(Preferences::default().resolve(DESK).unwrap());
    let original = draft.layout.clone();
    draft.adjust_key(0, 1);
    draft.adjust_amount(-60);
    assert_eq!(draft::ratio(draft.selected().unwrap()), 0.0);
    draft.undo();
    draft.undo();
    assert_eq!(draft.layout, original);
    for input in CALIBRATION_ORDER
        .into_iter()
        .map(source)
        .chain(PADDLES.into_iter().map(str::to_owned))
        .chain(["stick.left".into(), "stick.right".into()])
    {
        draft.input = input;
        for action in draft.actions() {
            draft.choose(&action);
            draft.adjust_amount(9999);
            assert!(
                Layout::decode(&serde_json::json!(&draft.layout)).is_some(),
                "{:?}",
                draft.selected()
            );
        }
    }
}

#[test]
fn portable_compatibility_distinguishes_device_capability_and_link() {
    let model = Preferences::default().resolve(DESK).unwrap();
    let b = &model.bindings[0];
    assert_eq!(compatibility(&model, b, 0, None, &[]), Support::Unsupported);
    assert_eq!(compatibility(&model, b, 1, None, &[]), Support::Direct);
    assert_eq!(
        compatibility(&model, b, 1, Some(&[]), &[]),
        Support::Unsupported
    );
    assert_eq!(compatibility(&model, b, 2, None, &[]), Support::Link);
    assert_eq!(compatibility(&model, b, 3, None, &[]), Support::Unknown);
    assert_eq!(
        compatibility(&model, b, 1, None, &["mouse".into()]),
        Support::Unsupported
    );
    let mut buttons = Preferences::default().resolve(SWAP).unwrap();
    assert_eq!(
        buttons
            .bindings
            .iter()
            .filter_map(|b| draft::native_swap(&buttons, b))
            .count(),
        2
    );
    buttons.bindings.pop();
    assert_eq!(
        compatibility(&buttons, &buttons.bindings[0], 0, None, &[]),
        Support::Unsupported
    );
    assert!(
        model
            .bindings
            .iter()
            .all(|b| draft::native_pair(b).is_none())
    );
}

#[test]
fn internal_preview_honors_thresholds_and_releases_on_neutral() {
    let profile = Preferences::default().resolve(DESK).unwrap();
    let s = LivePadSnapshot {
        left_stick: (-0.77, 0.04),
        right_trigger: 0.18,
        left_trigger: 0.21,
        ..Default::default()
    };
    let actions = profile
        .bindings
        .iter()
        .flat_map(|b| draft::active(b, &s))
        .collect::<Vec<_>>();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].key.as_deref(), Some("KeyA"));
    assert_eq!(actions[1].action, "mouse.right");
    let diagonal = LivePadSnapshot {
        left_stick: (0.8, -0.7),
        ..Default::default()
    };
    let keys = draft::active(&profile.bindings[0], &diagonal);
    assert_eq!(
        keys.iter()
            .filter_map(|b| b.key.as_deref())
            .collect::<Vec<_>>(),
        ["KeyW", "KeyD"]
    );
    assert!(
        !profile
            .bindings
            .iter()
            .any(|b| !draft::active(b, &Default::default()).is_empty())
    );
}

#[test]
fn digital_trigger_preview_uses_the_same_level_as_the_diagram() {
    let layout = Preferences::default().resolve(DESK).unwrap();
    for button in [PadButton::LeftTrigger, PadButton::RightTrigger] {
        let binding = layout
            .bindings
            .iter()
            .find(|b| b.input == source(button))
            .unwrap();
        let mut snap = LivePadSnapshot {
            pressed_mask: gamepad::telemetry::button_bit(button),
            ..Default::default()
        };
        assert_eq!(draft::active(binding, &snap), std::slice::from_ref(binding));
        snap.left_trigger = 0.1;
        snap.right_trigger = 0.1;
        assert!(draft::active(binding, &snap).is_empty());
    }
}

#[test]
fn revision_cannot_clobber_other_updates_and_invalidates_local_link() {
    let mut p = Preferences::default();
    let mut old = p.resolve(DESK).unwrap();
    old.id = "mine".into();
    assert!(p.insert(serde_json::json!(&old)));
    let mut local = Local {
        beta: true,
        ..Default::default()
    };
    local.links.insert(
        old.id.clone(),
        service::Link {
            layout: old.clone(),
            target: "local".into(),
            output: String::new(),
        },
    );
    let mut edit = old.clone();
    edit.name = "New".into();
    let next = p.revise(&old, &edit).unwrap();
    assert_eq!(next.revision, 2);
    assert_eq!(next.id, old.id);
    assert!(local.matching(&old).is_some());
    assert!(local.matching(&next).is_none());
    assert!(p.revise(&old, &edit).is_none());
    assert_eq!(p.resolve("mine"), Some(next));
}

fn wait_for(view: &Entity<ButtonMapPanel>, cx: &mut TestAppContext, ok: impl Fn(&Studio) -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| ok(view.read(cx).studio.as_ref().unwrap())) {
            return;
        }
        assert!(Instant::now() < until, "studio operation did not complete");
        std::thread::yield_now();
    }
}
fn press(btn: PadButton, cx: &mut TestAppContext) {
    cx.update(|cx| assert!(gamepad::dispatch_raw_button(btn, ControllerKind::Xbox, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn controller_studio_gamepad_creates_and_assigns_without_changing_global(cx: &mut TestAppContext) {
    use PadButton::*;
    let (handle, _) = open_host(cx);
    let game = GameId::new(Runner::Gog, "studio-flow");
    cx.update(|cx| {
        backend(cx).settings.set_game_value(
            &game,
            "iroriControllerProfile",
            Some("reserve".into()),
        );
    });
    let view = cx
        .update_window(handle, |_, w, cx| {
            let view = open_editor(Some(game.clone()), None, w, cx);
            w.refresh();
            drop(w.draw(cx));
            view
        })
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    for (input, count) in [
        (LeftStickClick, 1),
        (RightStickClick, 2),
        (RightTrigger, 2),
        (LeftTrigger, 3),
        (South, 1),
    ] {
        press(North, cx);
        press(input, cx);
        for _ in 0..count {
            press(DPadRight, cx)
        }
    }
    press(West, cx);
    press(DPadRight, cx);
    cx.read(|cx| {
        let studio = view.read(cx).studio.as_ref().unwrap();
        let preset = Preferences::default().resolve(DESK).unwrap();
        assert_eq!(studio.draft.layout.bindings, preset.bindings);
        assert!(
            backend(cx)
                .settings
                .app()
                .controller
                .universal
                .profiles
                .is_empty()
        );
    });
    press(RightShoulder, cx);
    press(South, cx);
    press(South, cx);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.page, Page::Test);
        assert!(s.trial.is_none() && s.confirm.is_none() && s.notice.is_none());
    });
    press(Start, cx); // Exit the local preview.
    press(RightShoulder, cx);
    press(North, cx);
    press(South, cx);
    cx.update_window(handle, |_, w, cx| {
        w.refresh();
        drop(w.draw(cx));
    })
    .unwrap();
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert!(s.keyboard.is_some());
        assert_ne!(s.name.read(cx).value().as_str(), s.draft.base.name);
    });
    press(East, cx);
    press(South, cx);
    wait_for(&view, cx, |s| !s.busy && s.custom());
    let saved = cx.read(|cx| view.read(cx).studio.as_ref().unwrap().draft.layout.clone());
    assert_ne!(saved.name, blank(&Preferences::default()).name);
    cx.read(|cx| {
        assert_eq!(
            backend(cx)
                .settings
                .game_string_override(&game, "iroriUniversalProfile")
                .as_deref(),
            Some(saved.id.as_str())
        )
    });
    // The primary button now opens local linking; it cannot link, run a
    // trial or save a second copy merely because A was pressed again.
    press(South, cx);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.page, Page::Test);
        assert_eq!(s.destination, local_platform());
        assert_eq!(s.items()[s.cursor], Item::Link);
        assert!(!s.busy && s.trial.is_none() && s.confirm.is_none());
    });
    press(Start, cx);
    press(DPadUp, cx);
    press(DPadUp, cx);
    press(South, cx);
    let raw = cx.update(|cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert_eq!(
        Layout::decode(&serde_json::from_str(&raw).unwrap()),
        Some(saved.clone())
    );
    let mut other = saved.clone();
    other.revision = 22;
    other.name = "Shared".into();
    cx.update(|cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            serde_json::to_string(&other).unwrap(),
        ))
    });
    press(DPadRight, cx);
    press(South, cx);
    wait_for(&view, cx, |s| !s.busy && s.sharing.conflict.is_some());
    press(South, cx);
    wait_for(&view, cx, |s| !s.busy && s.page == Page::Edit);
    cx.read(|cx| {
        let restored = &view.read(cx).studio.as_ref().unwrap().draft.base;
        assert_ne!(restored.id, saved.id);
        assert_eq!(restored.revision, other.revision);
        assert_eq!(restored.bindings, other.bindings);
    });
    press(East, cx);
    cx.read(|cx| {
        let b = backend(cx);
        assert!(!gamepad::is_capturing(cx));
        assert_eq!(
            b.settings
                .game_string_override(&game, "iroriControllerBackend")
                .as_deref(),
            Some("auto")
        );
        assert_eq!(
            b.settings
                .game_string_override(&game, "iroriUniversalProfile")
                .as_deref(),
            Some(saved.id.as_str())
        );
        assert_eq!(
            b.settings
                .game_string_override(&game, "iroriControllerProfile")
                .as_deref(),
            Some("reserve")
        );
        assert_eq!(
            b.settings.app().controller.universal.resolve(&saved.id),
            Some(saved)
        );
        assert!(b.settings.app().controller.universal.active.is_empty());
        b.settings.remove_game(&game);
    });
}

#[gpui_kit::test]
fn controller_studio_cancel_and_release_do_not_save_or_keep_the_device(cx: &mut TestAppContext) {
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    press(PadButton::North, cx);
    press(PadButton::East, cx);
    assert!(!cx.read(|cx| view.read(cx).studio.as_ref().unwrap().listening));
    press(PadButton::North, cx);
    press(PadButton::Select, cx);
    press(PadButton::DPadRight, cx);
    press(PadButton::East, cx);
    cx.read(|cx| assert!(gamepad::is_capturing(cx)));
    press(PadButton::East, cx);
    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        assert!(
            backend(cx)
                .settings
                .app()
                .controller
                .universal
                .profiles
                .is_empty()
        );
    });
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn studio_asks_which_identical_controller_to_use_and_never_retargets_an_absent_one(
    cx: &mut TestAppContext,
) {
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some() && !s.discovering);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |panel, cx| {
            let s = panel.studio.as_mut().unwrap();
            s.go(Page::Test);
            s.draft = Draft::new(Preferences::default().resolve(DESK).unwrap());
            s.devices.targets = vec![
                ("pad-1".into(), "Pro".into()),
                ("pad-2".into(), "Pro".into()),
            ];
            s.reset_name(w, cx);
            let name = |s: &Studio| s.field(Item::Device, ControllerKind::Xbox).1;
            assert_eq!(name(s), t("game.common.select"));
            s.apply(Item::Device, 1, w, cx);
            let first = name(s);
            s.apply(Item::Device, 1, w, cx);
            assert_ne!(name(s), first);
            s.local.beta = true;
            s.local.links.insert(
                DESK.into(),
                service::Link {
                    layout: s.draft.layout.clone(),
                    target: "pad-2".into(),
                    output: String::new(),
                },
            );
            s.reset_name(w, cx);
            assert!(s.linked(cx));
            s.devices.targets.pop();
            s.reset_name(w, cx);
            assert_eq!(name(s), t("game.common.select"));
            assert!(s.disabled(Item::Trial, cx));
            s.devices.targets.clear();
            s.reset_name(w, cx);
            assert!(s.disabled(Item::Trial, cx));
            assert_eq!(s.local.links[DESK].target, "pad-2");
            s.apply(Item::Link, 1, w, cx);
            assert!(s.disabled(Item::Link, cx));
            assert!(!s.disabled(Item::Preview, cx));
            assert!(s.confirm.is_none() && s.trial.is_none());
        })
    })
    .unwrap();
    press(PadButton::East, cx);
}

#[gpui_kit::test]
fn local_preview_captures_buttons_without_editing_or_leaving_the_page(cx: &mut TestAppContext) {
    use PadButton::*;
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    press(RightShoulder, cx);
    press(South, cx);
    for btn in [
        DPadDown,
        DPadLeft,
        DPadUp,
        DPadRight,
        LeftShoulder,
        RightShoulder,
        LeftTrigger,
        RightTrigger,
        South,
        West,
        North,
        Select,
        Guide,
        LeftStickClick,
        RightStickClick,
        East,
    ] {
        press(btn, cx);
        cx.read(|cx| {
            let s = view.read(cx).studio.as_ref().unwrap();
            assert_eq!(s.page, Page::Test, "{btn:?}");
            assert_eq!(s.items()[s.cursor], Item::Preview, "{btn:?}");
            assert_eq!(s.destination, local_platform());
            assert!(s.trial.is_none() && s.confirm.is_none() && !s.dirty(cx));
            assert!(gamepad::is_capturing(cx));
        });
    }
    press(Start, cx);
    press(DPadDown, cx);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.items()[s.cursor], Item::Platform);
    });
    press(East, cx);
    cx.read(|cx| assert!(!gamepad::is_capturing(cx)));
}

#[gpui_kit::test]
fn timed_trial_keeps_the_live_diagram_responsive_without_navigating(cx: &mut TestAppContext) {
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |panel, cx| {
            let s = panel.studio.as_mut().unwrap();
            s.go(Page::Test);
            let (stop, _cancel) = tokio::sync::oneshot::channel();
            s.trial = Some(stop);
            s.busy = true;
            let mut snap = LivePadSnapshot::default();
            s.motion.prime(&snap);
            snap.left_stick = (0., 1.);
            assert!(s.on_snapshot(&snap, w, cx));
            assert_eq!(s.cursor, 0);
            s.cancel_trial();
            s.busy = false;
        })
    })
    .unwrap();
    press(PadButton::East, cx);
}

#[gpui_kit::test]
fn controller_studio_sticks_navigate_once_detect_and_never_edit_a_preview(cx: &mut TestAppContext) {
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    let snap = |y: f32, x: f32| LivePadSnapshot {
        left_stick: (0., y),
        right_stick: (x, 0.),
        ..Default::default()
    };
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |panel, cx| {
            let s = panel.studio.as_mut().unwrap();
            s.motion.prime(&snap(1., 0.));
            for v in [0.9, 0.4, 0.8] {
                s.on_snapshot(&snap(v, 0.), w, cx);
            }
            assert_eq!(s.cursor, 0);
            for v in [0., 1., 0.8, 0.4, 0.85] {
                s.on_snapshot(&snap(v, 0.), w, cx);
            }
            assert_eq!(s.cursor, 1);
            s.listening = true;
            s.on_snapshot(&snap(0., -1.), w, cx);
            assert_eq!(s.draft.input, "stick.right");
            assert!(!s.listening);
            assert_eq!(s.items()[s.cursor], Item::Action);
            s.go(Page::Test);
            s.move_cursor(1);
            let platform = s.destination;
            for v in [-1., 0., 1.] {
                s.on_snapshot(&snap(v, 0.), w, cx);
            }
            assert_eq!(s.items()[s.cursor], Item::Platform);
            assert_eq!(s.destination, platform);
            assert!(s.trial.is_none());
            s.destination = 0;
            assert_eq!(s.items(), [Item::Preview, Item::Platform]);
        })
    })
    .unwrap();
    press(PadButton::East, cx);
}

#[gpui_kit::test]
fn controller_studio_keeps_the_requested_profile_across_discard_confirmation(
    cx: &mut TestAppContext,
) {
    let (handle, _) = open_host(cx);
    let view = cx
        .update_window(handle, |_, w, cx| open_editor(None, None, w, cx))
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |panel, cx| {
            let s = panel.studio.as_mut().unwrap();
            s.apply(Item::Action, 1, w, cx);
            assert!(s.dirty(cx));
            s.apply(Item::Profile, -1, w, cx);
            assert_eq!(s.confirm, Some(Item::Profile));
            assert!(s.dirty(cx));
        })
    })
    .unwrap();
    press(PadButton::South, cx);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.draft.base.id, DESK);
        assert!(!s.dirty(cx));
    });
    press(PadButton::East, cx);
}

#[gpui_kit::test]
fn controller_studio_confirmed_game_copy_preserves_shared_profile_and_native_overrides(
    cx: &mut TestAppContext,
) {
    use PadButton::*;
    let (handle, _) = open_host(cx);
    let game = GameId::new(Runner::Gog, "studio-confirm-copy");
    let other = GameId::new(Runner::Gog, "studio-consumer");
    let mut source = Preferences::default().resolve(DESK).unwrap();
    source.id = "shared-template".into();
    source.name = "Shared".into();
    cx.update(|cx| {
        let b = backend(cx);
        b.settings.update_app(|app| {
            let p = &mut app.controller.universal;
            assert!(p.insert(serde_json::json!(&source)));
            p.active = source.id.clone();
        });
        b.settings.assign_controller_layout(&game, &source.id);
        b.settings.assign_controller_layout(&other, &source.id);
        b.settings
            .set_game_value(&game, "iroriControllerProfile", Some("native".into()));
    });
    cx.run_until_parked();
    let view = cx
        .update_window(handle, |_, w, cx| {
            open_editor(Some(game.clone()), None, w, cx)
        })
        .unwrap();
    wait_for(&view, cx, |s| s.library.is_some());
    cx.read(|cx| assert!(view.read(cx).studio.as_ref().unwrap().assigned(cx)));
    for btn in [DPadDown, DPadDown, DPadDown, DPadRight, Start, South] {
        press(btn, cx)
    }
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.confirm, Some(Item::Assign));
        assert!(!s.busy);
        assert_eq!(
            backend(cx)
                .settings
                .app()
                .controller
                .universal
                .profiles
                .len(),
            1
        );
    });
    press(East, cx);
    cx.read(|cx| assert!(view.read(cx).studio.as_ref().unwrap().confirm.is_none()));
    press(South, cx);
    press(South, cx);
    wait_for(&view, cx, |s| !s.busy && s.draft.base.id != source.id);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert!(s.assigned(cx));
        let b = backend(cx);
        let p = &b.settings.app().controller.universal;
        assert_eq!(p.active, source.id);
        assert_eq!(p.resolve(&source.id).as_ref(), Some(&source));
        assert_ne!(s.draft.base.bindings, source.bindings);
        for (id, expected) in [(&game, &s.draft.base.id), (&other, &source.id)] {
            assert_eq!(
                b.settings
                    .game_string_override(id, "iroriUniversalProfile")
                    .as_ref(),
                Some(expected)
            );
        }
        assert_eq!(
            b.settings
                .game_string_override(&game, "iroriControllerProfile")
                .as_deref(),
            Some("native")
        );
        b.settings.remove_game(&game);
        b.settings.remove_game(&other);
    });
    press(East, cx);
}
