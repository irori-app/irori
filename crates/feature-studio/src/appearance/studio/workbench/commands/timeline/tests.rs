use super::*;

#[test]
fn reuse_a_long_track_on_a_different_screen_with_local_trigger_and_condition() {
    let mut from = Rule::preset(Event::Page, "banner", true);
    from.duration_ms = 270;
    from.delay_ms = 30;
    from.keyframes = vec![
        Keyframe {
            ease: None,
            at: 32,
            value: 80,
        },
        Keyframe {
            ease: None,
            at: 60,
            value: 45,
        },
    ];
    let mut to = Rule::preset(Event::Move, "cards", false);
    to.when.installed = Some(false);
    let result = transfer(&from, &to);
    assert_eq!(result.target, "cards");
    assert_eq!(result.event, Event::Move);
    assert_eq!(result.when, to.when);
    assert_eq!(result.keyframes, from.keyframes);
    assert!(result.duration_ms + result.delay_ms <= Event::Move.limit_ms());
    assert!(result.duration_ms > result.delay_ms && result.delay_ms > 0);
    assert_eq!(result.effect, to.effect);
}

#[test]
fn midway_uses_widest_available_gap_in_order() {
    let mut keys = vec![];
    for _ in 0..MAX_KEYS {
        let (i, k) = midway(&keys);
        keys.insert(i, k);
    }
    assert_eq!(
        keys.iter().map(|k| k.at).collect::<Vec<_>>(),
        [12, 25, 37, 50, 62, 75]
    );
}

#[test]
fn finish_together_preserves_tracks_and_the_immediate_cover() {
    let mut cover = Rule::preset(Event::Page, "cover", true);
    cover.shared_cover = true;
    cover.duration_ms = 180;
    let mut title = Rule::preset(Event::Page, "title", false);
    title.duration_ms = 90;
    title.delay_ms = 30;
    let joined = rendezvous(vec![title.clone(), cover.clone()]);
    assert_eq!(joined[1], cover);
    assert_eq!(joined[0].delay_ms, 90);
    assert_eq!(joined[0].effect, title.effect);
    assert_eq!(rendezvous(joined.clone()), joined);
    cover.shared_cover = false;
    cover.delay_ms = 30;
    let both = rendezvous(vec![title, cover]);
    assert!(both.iter().all(|r| r.delay_ms + r.duration_ms == 210));
}

#[test]
fn cascades_preserve_effects_and_fit_the_entire_event() {
    let tracks: Vec<_> = ["title", "cover", "banner"]
        .iter()
        .map(|id| Rule::preset(Event::Page, *id, false))
        .collect();
    for reverse in [false, true] {
        let result = cascade(tracks.clone(), reverse);
        assert_eq!(
            result.first().unwrap().target,
            if reverse { "banner" } else { "title" }
        );
        assert_eq!(result.first().unwrap().delay_ms, 0);
        assert!(result.windows(2).all(|w| w[0].delay_ms < w[1].delay_ms));
        for r in result {
            assert_eq!(r.effect, tracks.first().unwrap().effect);
            assert!(r.duration_ms > 0 && r.delay_ms + r.duration_ms <= r.event.limit_ms());
        }
    }
}
