use super::*;
use crate::{
    scenes::{
        Facts, Prepared, Preset,
        geometry::Viewport,
        motion::{Motion as Rules, Rule},
    },
    surfaces::Template,
};
use irori_settings_schema::settings::SceneChoice;

fn prepared(rules: Vec<Rule>) -> Prepared {
    let mut design = Preset::Compact.scene(Template::Game);
    design.options.cover_right = Some(false);
    design.motion = Some(Rules { version: 1, rules });
    design.prepare("desktop.game").unwrap()
}

fn plan(scene: &Prepared, right: bool) -> GameFlow<'_> {
    GameFlow::resolve(
        scene,
        Viewport::content(1440., 16.),
        Facts::default(),
        &SceneChoice {
            layout: true,
            motion: true,
            cover_right: Some(right),
            ..Default::default()
        },
    )
    .unwrap()
}

fn sample(state: &mut LayoutMotion, flow: &GameFlow<'_>, time: u64, id: &str) -> Option<Frame> {
    let mut pass = state.begin(flow, Safety::default())?;
    pass.now = time;
    pass.sample(flow, flow.plan.get(id).unwrap())
}

#[test]
fn move_resolves_group_direction_distance_duration_and_repeat_without_a_queue() {
    let scene = prepared(vec![Rule::preset(Event::Move, "rail", true)]);
    let left = plan(&scene, false);
    let right = plan(&scene, true);
    let mut state = LayoutMotion::default();
    assert!(sample(&mut state, &left, 0, "cover").is_none());
    let start = sample(&mut state, &right, 10, "cover").unwrap();
    assert!(start.x_rem < 0. && start.x_rem >= -0.35);
    assert_eq!(start.y_rem, 0.);
    let mid = sample(&mut state, &right, 110, "cover").unwrap();
    assert!(mid.x_rem > start.x_rem && mid.x_rem < 0.);
    assert!(sample(&mut state, &right, 210, "cover").is_none());
    let reverse = sample(&mut state, &left, 230, "cover").unwrap();
    assert!(reverse.x_rem > 0.);
    assert!(sample(&mut state, &right, 245, "cover").is_none());
    assert!(sample(&mut state, &right, 300, "cover").is_none());
    assert!(sample(&mut state, &right, 500, "cover").is_none());
    let mut slight = plan(&scene, true);
    slight
        .plan
        .nodes
        .iter_mut()
        .find(|p| p.id == "cover")
        .unwrap()
        .rect
        .x += 0.0625;
    let small = sample(&mut state, &slight, 620, "cover").unwrap();
    assert!((small.x_rem + 0.0625).abs() < 0.0001);
}

#[test]
fn move_changes_only_the_tint_of_a_live_action() {
    let scene = prepared(vec![Rule::preset(Event::Move, "surface", true)]);
    let mut state = LayoutMotion::default();
    assert!(sample(&mut state, &plan(&scene, false), 0, "actions").is_none());
    let frame = sample(&mut state, &plan(&scene, true), 50, "actions").unwrap();
    assert!(frame.tint > 0.);
    assert_eq!(Frame { tint: 0., ..frame }, Frame::REST);
}

#[test]
fn page_entry_never_replays_after_completion_or_suspension() {
    let scene = prepared(vec![Rule::preset(Event::Page, "surface", true)]);
    let flow = plan(&scene, false);
    for policy in [
        Safety {
            reduced: true,
            ..Default::default()
        },
        Safety {
            hidden: true,
            ..Default::default()
        },
        Safety {
            high_contrast: true,
            ..Default::default()
        },
        Safety {
            power_saver: true,
            ..Default::default()
        },
    ] {
        let mut state = LayoutMotion::default();
        assert!(sample(&mut state, &flow, 0, "cover").is_some());
        assert!(state.begin(&flow, policy).is_none());
        assert!(sample(&mut state, &flow, 10, "cover").is_none());
        assert!(sample(&mut state, &flow, 100, "cover").is_none());
    }
    let mut state = LayoutMotion::default();
    assert!(sample(&mut state, &flow, 0, "cover").is_some());
    assert!(sample(&mut state, &flow, 320, "cover").is_none());
    assert!(sample(&mut state, &flow, 321, "cover").is_none());
    drop(state.begin(&flow, Safety::default()));
    assert!(sample(&mut state, &flow, 400, "cover").is_some());
}

#[test]
fn an_interruption_between_frames_forgets_delays_and_the_old_geometry() {
    let mut entry = Rule::preset(Event::Page, "cover", true);
    entry.duration_ms = 140;
    entry.delay_ms = 100;
    let scene = prepared(vec![entry, Rule::preset(Event::Move, "cover", true)]);
    let left = plan(&scene, false);
    let right = plan(&scene, true);
    let mut state = LayoutMotion::default();
    assert!(sample(&mut state, &left, 0, "cover").is_some());
    assert!(state.interrupt());
    assert!(!state.interrupt());
    assert!(sample(&mut state, &right, 80, "cover").is_none());
    assert!(sample(&mut state, &right, 120, "cover").is_none());
    assert!(sample(&mut state, &left, 150, "cover").is_some());
}

#[test]
fn local_entry_cannot_mask_a_group_veto_or_fill_in_for_move() {
    use crate::scenes::motion::Effect;
    let mut select = Rule::preset(Event::Select, "rail", true);
    select.effect = Effect::None;
    let page = Rule::preset(Event::Page, "cover", false);
    let scene = prepared(vec![
        page.clone(),
        select,
        Rule::preset(Event::Move, "cover", true),
    ]);
    let flow = plan(&scene, false);
    let cover = flow.plan.get("cover").unwrap();
    assert!(flow.playback(cover, Safety::default()).is_none());
    let direct = |ev| {
        flow.plan
            .playback(cover, &scene, flow.facts, Some(ev), 100, Safety::default())
    };
    assert!(direct(Event::Move).is_some());
    assert!(direct(Event::Select).is_none());
    assert!(direct(Event::Page).is_some());
    assert!(direct(Event::Switch).is_none());
    let mut muted_move = Rule::preset(Event::Move, "cover", true);
    muted_move.effect = Effect::None;
    let scene = prepared(vec![
        page,
        Rule::preset(Event::Select, "rail", true),
        muted_move,
    ]);
    let flow = plan(&scene, false);
    let cover = flow.plan.get("cover").unwrap();
    let direct = |ev| {
        flow.plan
            .playback(cover, &scene, flow.facts, Some(ev), 100, Safety::default())
    };
    assert!(direct(Event::Move).is_none());
    assert!(direct(Event::Select).is_some());
    assert_eq!(
        flow.playback(cover, Safety::default()),
        direct(Event::Select)
    );
}

#[test]
fn paused_host_frame_matches_the_studio_before_midpoint_hold_and_end() {
    use crate::scenes::motion::Keyframe;
    let mut select = Rule::preset(Event::Select, "cover", true);
    select.duration_ms = 100;
    select.delay_ms = 20;
    select.keyframes = vec![
        Keyframe {
            ease: None,
            at: 25,
            value: 60,
        },
        Keyframe {
            ease: None,
            at: 55,
            value: 60,
        },
    ];
    let scene = prepared(vec![select]);
    let flow = plan(&scene, false);
    let cover = flow.plan.get("cover").unwrap();
    let preview = flow
        .plan
        .playback(
            cover,
            &scene,
            flow.facts,
            Some(Event::Select),
            100,
            Safety::default(),
        )
        .unwrap();
    let mut state = LayoutMotion::default();
    for ms in [0, 19, 20, 45, 70, 70, 75, 119] {
        let expected = preview.sample(ms);
        assert_eq!(sample(&mut state, &flow, ms, "cover"), Some(expected));
    }
    assert!(sample(&mut state, &flow, 120, "cover").is_none());
    assert!(sample(&mut state, &flow, 360, "cover").is_none());
}
