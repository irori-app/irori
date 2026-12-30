//! A finite transition per target. The caller supplies time on a visible frame,
//! never a timer or a script from the theme.
mod channels;
mod gates;
use channels::Tracks;
pub use channels::{Channel, MAX_CHANNELS, MAX_SCENE_KEYS, Property, Shape};
pub use gates::{Gate, Reason, Signal};
mod keyframes;
pub mod layout;
use keyframes::Timing;
pub use keyframes::{Keyframe, MAX_KEYS};

use super::{Conditions, Facts, Kind, Node};
use crate::surfaces::Template;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Page,
    Move,
    Select,
    Switch,
    Menu,
    QuickAccess,
    Achievement,
    Launch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    None,
    Fade,
    Rise,
    Slide,
    Sequence,
    Shift,
    Tint,
    Lift,
    Scale,
    Dissolve,
    Spring,
    Cinema,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Linear,
    #[default]
    EaseOut,
    Smooth,
    Accelerate,
    Smoother,
    Damped,
}

impl Template {
    pub fn events(self) -> &'static [Event] {
        use Event::*;
        match self {
            Self::Game | Self::Home | Self::Library => &[Page, Move, Select, Switch],
            Self::Navigation | Self::Settings => &[Page, Move, Select],
            Self::Menu => &[Menu, Select],
            Self::QuickAccess => &[QuickAccess],
            Self::Achievement => &[Achievement],
            Self::Launch => &[Launch],
            Self::Dashboard => &[Page],
        }
    }
}

impl Template {
    /// Events the native host actually emits for a slot. Keep `events` as
    /// the document vocabulary so an old rule survives loading and export.
    pub fn slot_events(self, kind: Kind) -> &'static [Event] {
        use Event::*;
        match (self, kind) {
            (Self::Game, Kind::Banner) => &[Page, Move, Switch],
            (Self::Game, Kind::Cover) => &[Page, Move, Select],
            (Self::Game, Kind::Layer) => &[Page, Move],
            (Self::Game, _) if self.blocks().contains(&kind) => &[Page, Move],
            (Self::Home, Kind::Hero) => &[Page, Switch],
            (Self::Home, _) if self.blocks().contains(&kind) => &[Move, Select],
            (Self::Library, Kind::Cards)
            | (Self::Navigation, Kind::Links)
            | (Self::Settings, Kind::Groups)
            | (Self::Menu, Kind::Links | Kind::Shortcuts)
            | (Self::QuickAccess, Kind::Rows)
            | (Self::Achievement, Kind::Notice | Kind::Artwork)
            | (Self::Dashboard, Kind::Information | Kind::Rows)
            | (Self::Launch, Kind::Title | Kind::Artwork) => self.events(),
            _ => &[],
        }
    }
}

impl Node {
    /// Containers inherit the union of the roles underneath them. Resolve
    /// instances before calling this, just as the runtime resolves them.
    pub fn receives(&self, template: Template, event: Event) -> bool {
        template.slot_events(self.kind).contains(&event)
            || self
                .children
                .iter()
                .any(|child| child.receives(template, event))
    }
}

impl Event {
    pub const ALL: [Self; 8] = [
        Self::Page,
        Self::Move,
        Self::Select,
        Self::Switch,
        Self::Menu,
        Self::QuickAccess,
        Self::Achievement,
        Self::Launch,
    ];

    pub fn limit_ms(self) -> u16 {
        match self {
            Self::Page | Self::Launch => 320,
            Self::Move => 200,
            Self::Select => 140,
            Self::Switch => 240,
            Self::Menu => 180,
            Self::QuickAccess => 100,
            Self::Achievement => 300,
        }
    }

    pub fn effects(self) -> &'static [Effect] {
        use Effect::*;
        match self {
            Self::Page => &[None, Fade, Rise, Slide, Sequence],
            Self::Move => &[None, Shift],
            Self::Select => &[None, Tint, Lift, Scale],
            Self::Switch => &[None, Dissolve, Fade],
            Self::Menu => &[None, Slide, Fade],
            Self::QuickAccess => &[None, Fade, Tint],
            Self::Achievement => &[None, Fade, Rise, Spring],
            Self::Launch => &[None, Dissolve, Cinema],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub event: Event,
    pub target: String,
    pub effect: Effect,
    pub duration_ms: u16,
    #[serde(default)]
    pub delay_ms: u16,
    #[serde(default)]
    pub stagger_ms: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<Channel>,
    #[serde(default, skip_serializing_if = "super::is_default")]
    pub shared_cover: bool,
    #[serde(default)]
    pub curve: Curve,
    pub intensity: u8,
    #[serde(default)]
    pub when: Conditions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<Box<Gate>>,
}

impl Rule {
    pub fn preset(event: Event, target: impl Into<String>, expressive: bool) -> Self {
        use Effect::*;
        let effect = match event {
            Event::Page | Event::Achievement if expressive => Rise,
            Event::Page | Event::Achievement | Event::Menu => Fade,
            Event::Move => Shift,
            Event::Select if expressive => Scale,
            Event::Select | Event::QuickAccess => Tint,
            Event::Switch | Event::Launch => Dissolve,
        };
        Self {
            event,
            effect,
            target: target.into(),
            duration_ms: event.limit_ms().min(if expressive { 240 } else { 100 }),
            intensity: if expressive { 100 } else { 50 },
            delay_ms: 0,
            stagger_ms: 0,
            keyframes: vec![],
            channels: Vec::new(),
            shared_cover: false,
            curve: Curve::EaseOut,
            when: Conditions::default(),
            gate: Option::None,
        }
    }

    pub(super) fn check(&self, template: Template, count: usize) -> Result<()> {
        ensure!(
            template.events().contains(&self.event),
            "unsupported event for {template:?}"
        );
        ensure!(
            self.event.effects().contains(&self.effect),
            "effect not permitted for {:?}",
            self.event
        );
        ensure!(self.intensity <= 100, "intensity must be 0 to 100");
        ensure!(
            self.curve != Curve::Damped || self.event == Event::Achievement,
            "damped motion is limited to achievement notices"
        );
        ensure!(
            self.stagger_ms == 0 || self.effect == Effect::Sequence,
            "only a sequence can stagger"
        );
        let end = usize::from(self.delay_ms)
            + usize::from(self.duration_ms)
            + count
                .saturating_sub(1)
                .saturating_mul(usize::from(self.stagger_ms));
        ensure!(
            end <= usize::from(self.event.limit_ms()),
            "total motion exceeds {} ms",
            self.event.limit_ms()
        );
        if !self.channels.is_empty() || self.shared_cover {
            ensure!(
                template == Template::Game && self.event != Event::Move && self.target != "surface",
                "tracks require an individual game artwork event"
            );
            Tracks::compile(&self.channels)?;
        }
        if self.shared_cover {
            ensure!(
                self.event == Event::Page
                    && self.delay_ms == 0
                    && self.stagger_ms == 0
                    && self.gate.is_none()
                    && self.when == Conditions::default(),
                "shared covers need an immediate page entry"
            );
        }
        Timing::new(&self.keyframes)?;
        if let Some(gate) = &self.gate {
            gate.check(self.when)?;
        }
        self.when.check()
    }

    pub fn start(&self, facts: Facts, index: u8, policy: Safety) -> Option<Playback> {
        if policy.immediate() || self.blocked(facts).is_some() {
            return None;
        }
        let delay = self
            .delay_ms
            .saturating_add(self.stagger_ms.saturating_mul(u16::from(index)));
        if delay.saturating_add(self.duration_ms) > self.event.limit_ms() {
            return None;
        }
        Some(Playback {
            timing: Timing::new(&self.keyframes).ok()?,
            tracks: Tracks::compile(&self.channels).ok()?,
            effect: self.effect,
            curve: self.curve,
            amount: f32::from(self.intensity.min(100)) / 100.,
            duration: self.duration_ms,
            delay,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub version: u8,
    pub rules: Vec<Rule>,
}

impl Motion {
    pub(super) fn check_desktop(&self, id: &str) -> Result<()> {
        if !id.starts_with("desktop.") {
            let confined = |c| matches!(c, Curve::Accelerate | Curve::Smoother);
            for rule in &self.rules {
                ensure!(
                    !confined(rule.curve)
                        && !rule
                            .keyframes
                            .iter()
                            .chain(rule.channels.iter().flat_map(|c| &c.keys))
                            .any(|k| k.ease.is_some_and(confined)),
                    "desktop timing only"
                );
            }
        }
        Ok(())
    }
    pub fn check(&self, template: Template, targets: &BTreeSet<String>) -> Result<()> {
        use anyhow::Context as _;
        ensure!(self.version == 1, "motion.version must be 1");
        ensure!(self.rules.len() <= 64, "use at most 64 motion rules");
        let channel_count: usize = self.rules.iter().map(|r| r.channels.len()).sum();
        let key_count: usize = self
            .rules
            .iter()
            .map(|r| r.keyframes.len() + r.channels.iter().map(|c| c.keys.len()).sum::<usize>())
            .sum();
        ensure!(
            channel_count <= MAX_CHANNELS && key_count <= MAX_SCENE_KEYS,
            "use at most {MAX_CHANNELS} tracks and {MAX_SCENE_KEYS} keys per scene"
        );
        let mut seen = BTreeSet::new();
        for (index, rule) in self.rules.iter().enumerate() {
            ensure!(
                rule.target == "surface" || targets.contains(&rule.target),
                "rules[{index}].target must reference a current block"
            );
            ensure!(
                seen.insert((&rule.target, rule.event)),
                "rules[{index}] duplicates an event"
            );
            rule.check(template, targets.len())
                .with_context(|| format!("rules[{index}]"))?;
        }
        Ok(())
    }

    pub fn rule(&self, target: &str, event: Event) -> Option<&Rule> {
        self.rules
            .iter()
            .find(|rule| rule.event == event && rule.target == target)
    }
}

/// System and user limits also govern previews. Keep the full-strength
/// focus ring and final hit target outside the animated paint layer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Safety {
    pub reduced: bool,
    pub power_saver: bool,
    pub high_contrast: bool,
    pub opaque: bool,
    pub hidden: bool,
    pub repeating: bool,
}

impl Safety {
    pub fn immediate(self) -> bool {
        self.reduced
            || self.power_saver
            || self.high_contrast
            || self.opaque
            || self.hidden
            || self.repeating
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    timing: Timing,
    tracks: Tracks,
    pub effect: Effect,
    curve: Curve,
    amount: f32,
    duration: u16,
    delay: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub opacity: f32,
    pub scale: f32,
    pub tint: f32,
    pub x_rem: f32,
    pub y_rem: f32,
}

impl Frame {
    /// Keep live hit targets stationary and opaque. Studio uses this exact
    /// projection so it cannot promise movement of a native input.
    pub fn for_control(self) -> Self {
        let strength = self
            .tint
            .max((1. - self.opacity) * 0.25)
            .max((self.scale - 1.) * 4.)
            .max((self.y_rem.abs() + self.x_rem.abs()) * 0.3);
        Self {
            tint: strength.min(0.25),
            ..Self::REST
        }
    }

    pub const REST: Self = Self {
        opacity: 1.,
        scale: 1.,
        tint: 0.,
        x_rem: 0.,
        y_rem: 0.,
    };
}

impl Playback {
    pub fn at_intensity(mut self, percent: u8) -> Option<Self> {
        self.amount *= f32::from(percent.min(100)) / 100.;
        (self.amount > 0.).then_some(self)
    }

    pub fn total_ms(self) -> u16 {
        self.duration + self.delay
    }

    pub fn sample(self, elapsed_ms: u64) -> Frame {
        if elapsed_ms >= u64::from(self.total_ms()) {
            return Frame::REST;
        }
        let t = elapsed_ms.saturating_sub(u64::from(self.delay)) as f32 / f32::from(self.duration);
        let clock = t;
        let t = self.timing.sample(t, self.curve);
        let left = (1. - t) * self.amount;
        let pulse = (4. * t * (1. - t)).clamp(0., 1.) * self.amount;
        let mut frame = Frame::REST;
        match self.effect {
            Effect::None => {}
            Effect::Fade | Effect::Dissolve => frame.opacity = (1. - left).clamp(0., 1.),
            Effect::Rise | Effect::Sequence => frame.y_rem = 0.65 * left,
            Effect::Slide => frame.x_rem = -0.85 * left,
            Effect::Shift => frame.y_rem = 0.35 * left,
            Effect::Lift => frame.y_rem = -0.20 * pulse,
            Effect::Tint => frame.tint = 0.24 * pulse,
            Effect::Scale => frame.scale = 1. + 0.05 * pulse,
            Effect::Spring => frame.y_rem = left * (6. * t).cos() * 0.45,
            Effect::Cinema => {
                frame.opacity = (1. - left).clamp(0., 1.);
                frame.scale = 1. + 0.035 * left;
            }
        }
        self.tracks.project(&mut frame, clock, self.amount);
        frame
    }
}

/// One live transition per visual target. Replacing, hiding or finishing it
/// drops the previous artwork handle. A late callback must present its ticket.
#[derive(Debug, Default)]
pub struct Track<T> {
    ticket: u64,
    playing: Option<(u64, Playback, Option<T>)>,
}

impl<T> Track<T> {
    pub fn replace(&mut self, now: u64, playback: Option<Playback>, old: Option<T>) -> u64 {
        self.cancel();
        self.playing = playback.map(|p| (now, p, old));
        self.ticket
    }

    pub fn current(&self, ticket: u64) -> bool {
        self.ticket == ticket
    }

    pub fn cancel(&mut self) {
        self.ticket = self.ticket.wrapping_add(1);
        self.playing = None;
    }

    pub fn frame(&mut self, now: u64, safety: Safety) -> Option<(Frame, Option<&T>)> {
        let (start, playback, _) = self.playing.as_ref()?;
        let elapsed = now.saturating_sub(*start);
        if safety.immediate() || elapsed >= u64::from(playback.total_ms()) {
            self.cancel();
            return None;
        }
        self.playing
            .as_ref()
            .map(|(_, p, art)| (p.sample(elapsed), art.as_ref()))
    }
}
