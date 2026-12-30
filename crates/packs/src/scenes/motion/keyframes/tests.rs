use super::*;
#[test]
fn holds_and_reversals_follow_the_same_controlled_clock_after_delay() {
    let mut r = Rule::preset(Event::Page, "surface", true);
    r.effect = Effect::Fade;
    r.curve = Curve::Linear;
    r.duration_ms = 200;
    r.delay_ms = 20;
    r.keyframes = vec![
        Keyframe {
            ease: None,
            at: 20,
            value: 70,
        },
        Keyframe {
            ease: None,
            at: 50,
            value: 70,
        },
        Keyframe {
            ease: None,
            at: 80,
            value: 40,
        },
    ];
    r.check(Template::Game, 1).unwrap();
    let p = r.start(Default::default(), 0, Safety::default()).unwrap();
    for (ms, opacity) in [
        (0, 0.),
        (19, 0.),
        (20, 0.),
        (40, 0.35),
        (60, 0.7),
        (96, 0.7),
        (120, 0.7),
        (180, 0.4),
        (200, 0.7),
        (220, 1.),
    ] {
        assert!((p.sample(ms).opacity - opacity).abs() < 0.001, "{ms}");
    }
    assert_eq!(p.sample(220), Frame::REST);
    let mut track = Track::<usize>::default();
    track.replace(1000, Some(p), Some(4));
    assert!(track.frame(1010, Safety::default()).is_some());
    track.cancel();
    assert!(track.frame(1070, Safety::default()).is_none());
}

#[test]
fn invalid_envelopes_never_arm_or_reorder_silently() {
    let k = |at, value| Keyframe {
        ease: None,
        at,
        value,
    };
    for keys in [
        vec![k(0, 10)],
        vec![k(100, 1)],
        vec![k(25, 101)],
        vec![k(50, 10), k(40, 20)],
        vec![k(20, 10); 2],
        (1..=7).map(|i| k(i, i)).collect(),
    ] {
        let mut rule = Rule::preset(Event::Page, "surface", true);
        rule.keyframes = keys;
        assert!(rule.check(Template::Game, 1).is_err());
        assert!(
            rule.start(Default::default(), 0, Safety::default())
                .is_none()
        );
    }
}

#[test]
fn only_the_incoming_segment_uses_the_key_easing() {
    let key = Keyframe {
        at: 50,
        value: 50,
        ease: Some(Curve::EaseOut),
    };
    let timing = Timing::new(&[key]).unwrap();
    assert!((timing.sample(0.25, Curve::Linear) - 0.4375).abs() < 0.001);
    assert_eq!(timing.sample(0.5, Curve::Linear), 0.5);
    assert_eq!(timing.sample(0.75, Curve::Linear), 0.75);
    assert!(
        Timing::new(&[Keyframe {
            ease: Some(Curve::Damped),
            ..key
        }])
        .is_err()
    );
}

#[test]
fn desktop_timings_are_bounded_monotone_and_local_to_the_incoming_segment() {
    for curve in [Curve::Accelerate, Curve::Smoother] {
        let mut previous = 0.;
        for i in 0..=100 {
            let p = ease(i as f32 / 100., curve);
            assert!(p >= previous && p <= 1.);
            previous = p;
        }
        assert_eq!(previous, 1.);
        let timing = Timing::new(&[Keyframe {
            at: 50,
            value: 50,
            ease: Some(curve),
        }])
        .unwrap();
        assert!((timing.sample(0.125, Curve::Linear) - ease(0.25, curve) / 2.).abs() < 0.0001);
        assert_eq!(timing.sample(0.75, Curve::Linear), 0.75);
    }
}
