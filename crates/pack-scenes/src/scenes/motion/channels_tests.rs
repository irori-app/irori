use super::*;

#[test]
fn independent_windows_finish_at_rest_and_cancel_immediately() {
    let mut rule = Rule::preset(Event::Page, "cover", true);
    rule.effect = Effect::Fade;
    rule.duration_ms = 200;
    let channel = |property, amount, start, end| Channel {
        property,
        amount,
        start,
        end,
        shape: Shape::Linear,
        keys: vec![],
    };
    rule.channels = vec![
        channel(Property::X, -100, 0, 100),
        channel(Property::Scale, 10, 50, 100),
        channel(Property::Opacity, 80, 0, 50),
    ];
    let play = rule.start(Facts::default(), 0, Safety::default()).unwrap();
    let mid = play.sample(100);
    assert_eq!(mid.x_rem, -0.5);
    assert_eq!(mid.scale, 1.1);
    assert_eq!(mid.opacity, 1.);
    assert_eq!(play.sample(200), Frame::REST);
    for percent in [0, 25, 50, 75, 100] {
        let mut track = Track::default();
        let first = track.replace(0, Some(play), Some(1));
        track.replace(percent * 2, Some(play), Some(2));
        assert!(!track.current(first));
        assert!(
            track
                .frame(
                    percent * 2,
                    Safety {
                        reduced: true,
                        ..Default::default()
                    }
                )
                .is_none()
        );
        assert!(track.frame(percent * 2 + 1, Safety::default()).is_none());
    }
}

#[test]
fn malformed_curves_and_duplicate_properties_rejected() {
    let mut c = Channel::new(Property::Scale);
    assert!(Tracks::compile(&[c.clone(), c.clone()]).is_err());
    for shape in [Shape::Steps(0), Shape::Bezier([0, 101, 100, 100])] {
        c.shape = shape;
        assert!(Tracks::compile(&[c.clone()]).is_err());
    }
    for shape in [
        Shape::Steps(4),
        Shape::Spring,
        Shape::Bezier([20, 80, 50, 100]),
    ] {
        for i in 0..=100 {
            assert!((0.0..=1.).contains(&shape.sample(i as f32 / 100.)));
        }
        assert_eq!(shape.sample(1.), 1.);
    }
}
