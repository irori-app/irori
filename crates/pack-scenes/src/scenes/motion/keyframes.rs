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
mod tests;
