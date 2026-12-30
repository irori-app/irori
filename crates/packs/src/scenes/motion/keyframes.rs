//! Normalize time once at activation. A frame is evaluated against a small
//! inline array. No allocation, document access or wall clock inside sampling.
use super::*;
pub const MAX_KEYS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    /// Percentage of the active duration, excluding delays.
    pub at: u8,
    /// Effect progress at this instant. Reversals and holds are intentional.
    pub value: u8,
    /// Incoming segment only. None preserves the track's existing curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Curve>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Timing {
    keys: [Keyframe; MAX_KEYS],
    len: u8,
}

impl Timing {
    pub(super) fn new(keys: &[Keyframe]) -> Result<Self> {
        ensure!(keys.len() <= MAX_KEYS, "use at most {MAX_KEYS} keyframes");
        let mut timing = Self::default();
        let mut prev = 0;
        for key in keys {
            ensure!(
                key.at > prev && key.at < 100,
                "keyframe positions must increase between 1 and 99%"
            );
            ensure!(key.value <= 100, "keyframe progress must be 0 to 100%");
            timing.keys[usize::from(timing.len)] = *key;
            timing.len += 1;
            ensure!(
                key.ease != Some(Curve::Damped),
                "choose linear, ease_out or smooth for a segment"
            );
            prev = key.at;
        }
        Ok(timing)
    }

    pub(super) fn sample(self, t: f32, curve: Curve) -> f32 {
        self.interpolate(t, |x| ease(x, curve))
    }

    pub(super) fn interpolate(self, t: f32, ease_segment: impl Fn(f32) -> f32) -> f32 {
        if self.len == 0 {
            return ease_segment(t);
        }
        let mut a = Keyframe::default();
        let mut b = Keyframe {
            ease: None,
            at: 100,
            value: 100,
        };
        for key in &self.keys[..usize::from(self.len)] {
            if t * 100. < f32::from(key.at) {
                b = *key;
                break;
            }
            a = *key;
        }
        let u = (t * 100. - f32::from(a.at)) / f32::from(b.at - a.at);
        let v = f32::from(a.value)
            + (f32::from(b.value) - f32::from(a.value))
                * b.ease
                    .map_or_else(|| ease_segment(u), |curve| ease(u, curve));
        v.clamp(0., 100.) / 100.
    }
}

fn ease(t: f32, curve: Curve) -> f32 {
    match curve {
        Curve::Linear => t,
        Curve::Accelerate => t * t * t,
        Curve::Smoother => t * t * t * (t * (t * 6. - 15.) + 10.),
        Curve::Smooth => t * t * (3. - 2. * t),
        Curve::EaseOut => 1. - (1. - t).powi(3),
        Curve::Damped => 1. - (1. - t).powi(3) * (6. * t).cos(),
    }
}

#[cfg(test)]
mod tests {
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
