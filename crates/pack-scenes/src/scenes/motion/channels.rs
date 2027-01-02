//! Compile separate timing windows on activation. No heap traffic while sampling.
use super::*;

pub const MAX_CHANNELS: usize = 24;
pub const MAX_SCENE_KEYS: usize = 384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    X,
    Y,
    Scale,
    Opacity,
    Tint,
}

impl Property {
    pub const ALL: [Self; 5] = [Self::X, Self::Y, Self::Scale, Self::Opacity, Self::Tint];

    pub fn limits(self) -> (i16, i16) {
        match self {
            Self::X | Self::Y => (-200, 200),
            Self::Scale => (-15, 15),
            Self::Opacity => (0, 100),
            Self::Tint => (0, 25),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Linear,
    #[default]
    EaseOut,
    Smooth,
    Steps(u8),
    Bezier([u8; 4]),
    Spring,
}

impl Shape {
    fn sample(self, t: f32) -> f32 {
        if t <= 0. || t >= 1. {
            return t.clamp(0., 1.);
        }
        match self {
            Self::Linear => t,
            Self::EaseOut => 1. - (1. - t).powi(3),
            Self::Smooth => t * t * (3. - 2. * t),
            Self::Steps(n) => (t * f32::from(n)).floor() / f32::from(n),
            Self::Spring => (1. - (1. - t).powi(2) * (8. * t).cos()).clamp(0., 1.),
            Self::Bezier([x1, y1, x2, y2]) => {
                let cubic = |s: f32, a: u8, b: u8| {
                    let r = 1. - s;
                    s * s * s + 0.03 * r * s * (r * f32::from(a) + s * f32::from(b))
                };
                let (mut lo, mut hi) = (0., 1.);
                for _ in 0..12 {
                    let mid = (lo + hi) * 0.5;
                    if cubic(mid, x1, x2) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cubic((lo + hi) * 0.5, y1, y2)
            }
        }
    }
}

/// X and Y use hundredths of a rem. Scale is a signed percentage delta.
/// Opacity uses the amount to subtract from 100%, tint a percentage to add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub property: Property,
    pub amount: i16,
    pub start: u8,
    pub end: u8,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Keyframe>,
}

impl Channel {
    pub fn new(property: Property) -> Self {
        let amount = match property {
            Property::X => -80,
            Property::Y => 60,
            Property::Scale => -8,
            Property::Opacity => 75,
            Property::Tint => 15,
        };
        Self {
            property,
            amount,
            start: 0,
            end: 100,
            shape: Shape::EaseOut,
            keys: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Segment {
    timing: Timing,
    shape: Shape,
    amount: i16,
    start: u8,
    end: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tracks([Segment; 5]);

impl Tracks {
    pub(super) fn compile(channels: &[Channel]) -> Result<Self> {
        let mut out = Self::default();
        ensure!(
            channels.len() <= Property::ALL.len(),
            "use at most five properties"
        );
        for c in channels {
            let lane = &mut out.0[c.property as usize];
            let (min, max) = c.property.limits();
            ensure!(lane.end == 0, "duplicate property {:?}", c.property);
            ensure!(
                (min..=max).contains(&c.amount) && c.start < c.end && c.end <= 100,
                "invalid amount or time range for {:?}",
                c.property
            );
            match c.shape {
                Shape::Steps(n) => ensure!((1..=24).contains(&n), "use 1 to 24 steps"),
                Shape::Bezier(coords) => {
                    ensure!(coords.iter().all(|v| *v <= 100), "invalid Bezier control")
                }
                _ => {}
            }
            *lane = Segment {
                timing: Timing::new(&c.keys)?,
                amount: c.amount,
                start: c.start,
                end: c.end,
                shape: c.shape,
            };
        }
        Ok(out)
    }

    pub(super) fn project(&self, frame: &mut Frame, clock: f32, amount: f32) {
        for (property, lane) in Property::ALL.into_iter().zip(&self.0) {
            if lane.end == 0 {
                continue;
            }
            let t = ((100. * clock - f32::from(lane.start)) / f32::from(lane.end - lane.start))
                .clamp(0., 1.);
            let progress = lane.timing.interpolate(t, |x| lane.shape.sample(x));
            let value = 0.01 * f32::from(lane.amount) * amount * (1. - progress);
            match property {
                Property::X => frame.x_rem = value,
                Property::Y => frame.y_rem = value,
                Property::Scale => frame.scale = 1. + value,
                Property::Opacity => frame.opacity = 1. - value,
                Property::Tint => frame.tint = value,
            }
        }
    }
}

impl Motion {
    pub fn shared_duration(&self) -> Option<u16> {
        let r = self.rules.iter().find(|r| r.shared_cover)?;
        (r.effect != Effect::None && r.intensity > 0 && r.duration_ms > 0).then_some(r.duration_ms)
    }

    pub fn check_targets(&self, root: Option<&Node>) -> Result<()> {
        for r in &self.rules {
            if r.channels.is_empty() && !r.shared_cover {
                continue;
            }
            let Some(node) = root.and_then(|n| n.find(&r.target)) else {
                anyhow::bail!("missing track recipient {}", r.target);
            };
            ensure!(
                (node.kind.decoration() || node.kind == Kind::Cover)
                    && Template::Game.slot_events(node.kind).contains(&r.event),
                "tracks require a supported artwork event"
            );
            ensure!(
                !r.shared_cover || node.kind == Kind::Cover,
                "only a cover can travel between pages"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "channels_tests.rs"]
mod tests;
