//! A platform may stop drawing at the instant visibility changes. Do not rely
//! on one more animation frame to invalidate the old preview.
use super::*;
use gpui_kit::WindowVisibility;

fn select_preview(p: &mut Player<'_>) {
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.panel(Pane::Motion);
    p.pick("cover");
    p.choose("select", |a| matches!(a, Action::Event(Event::Select)));
    p.choose("expressive",|a| matches!(a, Action::Change(Edit::Transition(rule)) if *rule==Rule::preset(Event::Select, "cover", true)));
    p.v.update(|win, cx| {
        cx.set_reduce_motion(false);
        assert!(!crate::host::pack_theme::scene::safety(win, cx).immediate());
    });
}

fn send(p: &mut Player<'_>, action: Action) -> Play {
    p.v.update(|win, cx| {
        p.view.update(cx, |editor, cx| {
            editor.invoke(action, win, cx);
            editor.studio.as_ref().unwrap().work.play.get()
        })
    })
}

fn stopped(p: &mut Player<'_>) -> bool {
    p.read(|ws| ws.play.get() == Play::Stop)
}

#[gpui_kit::test]
fn hidden_between_frames_invalidates_playback_and_the_paused_sample(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    let design = p.design();
    let profile = backend.settings.app().ui.pack_slots.clone();
    for play in [Play::Still(50), Play::Running(Instant::now(), true)] {
        assert!(send(&mut p, Action::Play(play)) != Play::Stop);
        p.v.simulate_visibility_change(WindowVisibility::Hidden);
        assert!(
            stopped(&mut p),
            "hidden editor retained the previous sample"
        );
        assert!(send(&mut p, Action::Play(play)) == Play::Stop);
        p.v.simulate_visibility_change(WindowVisibility::Visible);
        p.v.run_until_parked();
        assert!(stopped(&mut p));
        assert!(p.design() == design);
    }
    assert_eq!(profile, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn pausing_an_inactive_preview_does_not_resurrect_the_first_frame(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    assert!(stopped(&mut p));
    assert!(send(&mut p, Action::Pause) == Play::Stop);
    assert!(send(&mut p, Action::Play(Play::Still(45))) == Play::Still(45));
    assert!(send(&mut p, Action::Pause) == Play::Still(45));
    assert!(send(&mut p, Action::Play(Play::Stop)) == Play::Stop);
    assert!(send(&mut p, Action::Pause) == Play::Stop);
}

#[gpui_kit::test]
fn reduced_motion_and_leaving_motion_discard_the_sample(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    let design = p.design();
    let play = Action::Play(Play::Running(Instant::now(), true));
    assert!(matches!(send(&mut p, play.clone()), Play::Running(_, true)));
    p.v.update(|w, cx| {
        cx.set_reduce_motion(true);
        w.refresh();
        w.draw(cx).clear(cx);
    });
    assert!(stopped(&mut p));
    assert!(send(&mut p, play.clone()) == Play::Stop);
    p.v.update(|_, cx| cx.set_reduce_motion(false));
    assert!(stopped(&mut p));
    assert!(matches!(send(&mut p, play.clone()), Play::Running(_, true)));
    assert!(send(&mut p, Action::Pane(Pane::Design)) == Play::Stop);
    assert!(send(&mut p, play) == Play::Stop);
    assert!(p.design() == design);
}

#[gpui_kit::test]
fn saving_a_project_stops_the_preview_before_starting_background_work(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    let design = p.design();
    send(&mut p, Action::Play(Play::Still(22)));
    p.v.update(|w, cx| {
        p.view.update(cx, |sheet, cx| {
            sheet.work(w, cx, || Ok(()), |_, _, _, _| {});
            assert!(sheet.busy);
            assert!(sheet.studio.as_ref().unwrap().work.play.get() == Play::Stop);
        })
    });
    settle(p.v, &p.view);
    assert!(stopped(&mut p));
    assert!(p.design() == design);
}

#[gpui_kit::test]
fn timeline_tracks_keep_keys_and_coordinate_as_a_single_undo(cx: &mut TestAppContext) {
    use scenes::motion::Keyframe;
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    p.choose("timeline", |a| matches!(a, Action::Timeline));
    p.choose(
        "first key",
        |a| matches!(a,Action::Change(Edit::Transition(r)) if r.keyframes.len()==1),
    );
    p.choose("raise progress",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.keyframes==[Keyframe { ease:None, at:50,value:55}]));
    p.choose("shift key",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.keyframes==[Keyframe { ease:None, at:55,value:55}]));
    let key = Keyframe {
        ease: None,
        at: 55,
        value: 55,
    };
    p.choose(
        "copy timing",
        |a| matches!(a,Action::CopyTiming(rule) if rule.keyframes==[key]),
    );
    p.choose("simple", |a| matches!(a, Action::Mode(false)));
    p.panel(Pane::Motion);
    p.choose("subtle",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.intensity==50 && r.keyframes==[key]));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.panel(Pane::Motion);
    p.choose("page", |a| matches!(a, Action::Event(Event::Page)));
    p.choose("timeline", |a| matches!(a, Action::Timeline));
    p.choose("paste timing",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.event==Event::Page && r.keyframes==[key]));
    p.choose(
        "mark cover",
        |a| matches!(a,Action::Mark(id) if id=="cover"),
    );
    p.choose(
        "mark title",
        |a| matches!(a,Action::Mark(id) if id=="title"),
    );
    let prior = p.design();
    p.choose(
        "sync both",
        |a| matches!(a,Action::Change(Edit::Synchronize(rules)) if rules.len()==2),
    );
    let saved = p.design();
    let motion = saved.scenes["desktop.game"].motion.as_ref().unwrap();
    for id in ["title", "cover"] {
        let rule = motion.rule(id, Event::Page).unwrap();
        assert_eq!(rule.keyframes, [key]);
        assert_eq!(rule.intensity, 100);
    }
    assert_eq!(motion.rule("cover", Event::Select).unwrap().intensity, 50);
    p.press(gamepad::Alt);
    assert!(p.design() == prior);
    p.v.simulate_keystrokes("ctrl-y");
    assert!(p.design() == saved);
    assert_eq!(before, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn conditions_explain_the_winner_and_reject_a_conflicting_exclusion(cx: &mut TestAppContext) {
    use scenes::motion::{Reason, Signal};
    let (mut v, view, _) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    select_preview(&mut p);
    p.choose("conditions", |a| matches!(a, Action::Conditions));
    p.choose("require media",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.gate.as_ref().is_some_and(|g|g.all==[Signal::Media])));
    p.choose("provider or installed",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.gate.as_ref().is_some_and(|g|g.any==[Signal::Provider])));
    p.choose("other alternative",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.gate.as_ref().is_some_and(|g|g.any==[Signal::Provider,Signal::Installed])));
    p.choose("except loading",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.gate.as_ref().is_some_and(|g|g.not==[Signal::Loading])));
    let saved = p.design();
    p.choose("sample without media", |a| {
        matches!(a, Action::Sample(Sample::Missing))
    });
    p.read(|ws| {
        let rule = saved.scenes["desktop.game"]
            .motion
            .as_ref()
            .unwrap()
            .rule("cover", Event::Select)
            .unwrap();
        let facts = ws.motion_facts(1280, 800, 16., ws.audition);
        assert_eq!(rule.blocked(facts), Some(Reason::Required(Signal::Media)));
        let list = || ws.rows.iter().flatten();
        assert!(list().any(|b| b.label.starts_with("cover · ×") && b.read_only()));
        assert!(list().any(|b| b.error.as_ref() == Some(&t("addons.scene.conflict"))));
    });
    p.choose("normal", |a| matches!(a, Action::Sample(Sample::Normal)));
    p.read(|ws| {
        assert!(
            ws.rows
                .iter()
                .flatten()
                .any(|b| b.label.contains(t("addons.scene.matches").as_ref()) && b.read_only())
        )
    });
    assert!(p.design() == saved);
}
