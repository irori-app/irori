//! Optional desktop card bindings and library layouts. Units are fractions
//! of the containing area unless explicitly documented otherwise.
use super::*;

choices!(Metric, Minutes, Year, Progress, Width);
choices!(Op, Eq, Ne, Gt, Ge, Lt, Le);
choices!(
    Text, Publisher, Genre, Platform, Minutes, Percent, Developer, Title, Year
);
choices!(Event, Next, Previous, Toggle);
choices!(View, Grid, List);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Test {
    pub field: Metric,
    pub op: Op,
    pub value: f32,
}
impl Test {
    pub fn matches(&self, input: Option<f32>) -> bool {
        input.is_some_and(|n| match self.op {
            Op::Eq => n == self.value,
            Op::Ne => n != self.value,
            Op::Gt => n > self.value,
            Op::Ge => n >= self.value,
            Op::Lt => n < self.value,
            Op::Le => n <= self.value,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind: Option<Text>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub every: Vec<Test>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub either: Vec<Test>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}
fn unit(n: f32) -> bool {
    (0.0..=1.).contains(&n)
}
impl Layer {
    pub(super) fn check(&self, p: &Part, overlay: bool) -> Result<()> {
        ensure!(
            self.at.is_none_or(|[x, y]| overlay && unit(x) && unit(y)),
            "at needs an anchored layer and two fractions"
        );
        ensure!(
            self.bind.is_none()
                || matches!(
                    p.kind,
                    Field::Title
                        | Field::Developer
                        | Field::Status
                        | Field::Year
                        | Field::Time
                        | Field::Store
                ),
            "bind needs a text field"
        );
        ensure!(
            self.opacity.is_none_or(unit) && self.scale.is_none_or(|n| (0.25..=2.).contains(&n)),
            "invalid layer transform"
        );
        ensure!(
            self.every.len() + self.either.len() <= 8
                && self
                    .every
                    .iter()
                    .chain(&self.either)
                    .all(|t| (0.0..=10_000_000.).contains(&t.value)),
            "invalid expression"
        );
        Ok(())
    }
    pub fn accepts(&self, read: impl Fn(Metric) -> Option<f32>) -> bool {
        let test = |t: &Test| t.matches(read(t.field));
        self.every.iter().all(test) && (self.either.is_empty() || self.either.iter().any(test))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<u16>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    #[serde(default)]
    pub when: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<View>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub areas: BTreeMap<String, [f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbit: Option<Orbit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orbit {
    pub node: String,
    pub initial: String,
    pub states: BTreeMap<String, Pose>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub ms: u16,
    pub to: f32,
    pub bezier: [f32; 4],
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    /// Control points from left to right. XY are normalized, Z is distance.
    pub path: [[f32; 3]; 4],
    pub visible: u8,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub turn: f32,
    #[serde(default)]
    pub roll: f32,
    #[serde(default)]
    pub on: BTreeMap<Event, String>,
}
impl Layout {
    pub(super) fn check(&self) -> Result<()> {
        let s = &self.when;
        ensure!(
            [&s.platform, &s.collection, &s.category]
                .into_iter()
                .flatten()
                .all(|k| label(k))
                && s.min_width.is_none_or(|n| n <= 512),
            "invalid layout selector"
        );
        ensure!(
            self.view.is_some() || !self.areas.is_empty() || self.orbit.is_some(),
            "empty layout"
        );
        ensure!(self.areas.len() <= 12, "too many regions");
        for (name, &[x, y, w, h]) in &self.areas {
            ensure!(
                label(name)
                    && unit(x)
                    && unit(y)
                    && w > 0.
                    && h > 0.
                    && x + w <= 1.00001
                    && y + h <= 1.00001,
                "invalid region {name}"
            );
            for (other, &[a, b, c, d]) in self.areas.range(..name.clone()) {
                ensure!(
                    x + w <= a + 0.00001
                        || a + c <= x + 0.00001
                        || y + h <= b + 0.00001
                        || b + d <= y + 0.00001,
                    "overlapping regions {other} and {name}"
                );
            }
        }
        if let Some(o) = &self.orbit {
            o.check()?;
        }
        Ok(())
    }
}
impl Orbit {
    pub fn duration(&self) -> u32 {
        self.steps.iter().map(|s| u32::from(s.ms)).sum()
    }
    fn check(&self) -> Result<()> {
        ensure!(
            label(&self.node) && self.states.contains_key(&self.initial) && self.states.len() <= 6,
            "invalid orbit state"
        );
        for (id, p) in &self.states {
            ensure!(
                identifier(id)
                    && matches!(p.visible, 3 | 5 | 7 | 9)
                    && (0.08..=0.75).contains(&p.width)
                    && (0.1..=1.).contains(&p.height)
                    && p.turn.abs() <= 65.
                    && p.roll.abs() <= 45.,
                "invalid pose {id}"
            );
            ensure!(
                p.path
                    .iter()
                    .all(|&[x, y, z]| unit(x) && unit(y) && (0.0..=3.).contains(&z))
                    && p.on.values().all(|next| self.states.contains_key(next)),
                "invalid orbit path or transition"
            );
        }
        ensure!(
            self.steps.len() <= 6
                && self.duration() <= 600
                && self.steps.last().is_none_or(|s| s.to == 1.),
            "invalid orbit duration or endpoint"
        );
        for s in &self.steps {
            ensure!(
                s.ms >= 16 && (0.0..=1.25).contains(&s.to) && s.bezier.into_iter().all(unit),
                "invalid bezier step"
            );
        }
        Ok(())
    }
    pub fn sample(&self, mut ms: f32) -> f32 {
        let mut from = 0.;
        for step in &self.steps {
            let span = f32::from(step.ms);
            if ms < span {
                let t = (ms / span).max(0.);
                let [x1, y1, x2, y2] = step.bezier;
                let mut a = 0.;
                let mut b = 1.;
                for _ in 0..12 {
                    let m = (a + b) * 0.5;
                    if cubic([0., x1, x2, 1.], m) < t {
                        a = m
                    } else {
                        b = m
                    }
                }
                return from + (step.to - from) * cubic([0., y1, y2, 1.], a);
            }
            from = step.to;
            ms -= span;
        }
        1.
    }
}
fn cubic([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    let u = 1. - t;
    a * u * u * u + 3. * b * t * u * u + 3. * c * t * t * u + d * t * t * t
}
impl Pose {
    /// Project path around the viewport centre. Positive Z recedes.
    pub fn project(&self, offset: f32, aspect: f32) -> [f32; 6] {
        let q = (2. * offset / f32::from(self.visible.saturating_sub(1).max(1))).clamp(-1., 1.);
        let axis = |i: usize| {
            cubic(
                self.path.map(|v| v.get(i).copied().unwrap_or_default()),
                (q + 1.) * 0.5,
            )
        };
        let k = 1. / (1. + axis(2));
        let angle = (self.turn * q).to_radians();
        let (sin, cos) = self.roll.to_radians().sin_cos();
        let a = aspect.max(0.01);
        let (x, y) = ((axis(0) - 0.5) * a, axis(1) - 0.5);
        [
            0.5 + (x * cos - y * sin) / a,
            0.5 + x * sin + y * cos,
            self.width * k * angle.cos(),
            self.height * k,
            angle.sin() * 0.3,
            k,
        ]
    }
}
