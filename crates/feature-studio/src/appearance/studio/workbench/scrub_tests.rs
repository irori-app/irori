use super::*;
use scenes::motion::Keyframe;
#[test]
fn clips_snap_to_their_budget_and_keys_never_cross() {
    let mut r = Rule::preset(Event::Page, "cover", true);
    r.duration_ms = 200;
    r.delay_ms = 20;
    r.keyframes = vec![
        Keyframe {
            at: 30,
            value: 45,
            ease: None,
        },
        Keyframe {
            at: 75,
            value: 82,
            ease: None,
        },
    ];
    assert_eq!(hit(&r, 80, 4), Some(Part::Key(0)));
    assert_eq!(hit(&r, 217, 4), Some(Part::End));
    assert_eq!(hit(&r, 40, 4), Some(Part::Body));
    assert_eq!(shift(&r, Part::Key(0), 500).unwrap().keyframes[0].at, 74);
    assert_eq!(shift(&r, Part::Key(1), -500).unwrap().keyframes[1].at, 31);
    assert_eq!(
        shift(&r, Part::End, 900).unwrap().duration_ms,
        r.event.limit_ms() - 20
    );
    assert_eq!(
        shift(&r, Part::Body, 900).unwrap().delay_ms,
        r.event.limit_ms() - 200
    );
    r.shared_cover = true;
    assert!(shift(&r, Part::Body, 8).is_none());
}
