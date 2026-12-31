use super::*;
use crate::controller_map::tests::open_host;
use gpui_kit::TestAppContext;
use irori_core::Runner;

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
    press(RightShoulder, cx);
    press(South, cx);
    press(South, cx);
    cx.read(|cx| {
        let s = view.read(cx).studio.as_ref().unwrap();
        assert_eq!(s.page, Page::Test);
        assert!(s.trial.is_none() && s.confirm.is_none() && s.notice.is_none());
    });
    press(Start, cx);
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
    for _ in 0..3 {
        press(DPadDown, cx)
    }
    press(South, cx);
    press(South, cx);
    wait_for(&view, cx, |s| !s.busy);
    press(DPadDown, cx);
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
