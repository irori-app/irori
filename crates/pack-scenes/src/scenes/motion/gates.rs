//! A non-recursive predicate with one conjunction, one optional disjunction
//! and one exclusion set. Unknown signals never satisfy a negative check.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    Focus,
    Selected,
    Media,
    Installed,
    Achievements,
    Provider,
    Loading,
    Wide,
}

impl Signal {
    pub const ALL: [Self; 8] = [
        Self::Focus,
        Self::Selected,
        Self::Media,
        Self::Installed,
        Self::Achievements,
        Self::Provider,
        Self::Loading,
        Self::Wide,
    ];

    pub fn read(self, f: Facts) -> Option<bool> {
        match self {
            Self::Focus => f.focused,
            Self::Selected => f.selected,
            Self::Media => Some(f.media),
            Self::Installed => Some(f.installed),
            Self::Achievements => Some(f.achievements),
            Self::Provider => Some(f.provider),
            Self::Loading => f.loading,
            Self::Wide => f.wide,
        }
    }

    fn fixed(self, c: Conditions) -> Option<bool> {
        match self {
            Self::Media => c.media,
            Self::Installed => c.installed,
            Self::Achievements => c.achievements,
            Self::Provider => c.provider,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gate {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<Signal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<Signal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not: Vec<Signal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Disabled,
    Condition,
    Missing(Signal),
    Required(Signal),
    Excluded(Signal),
    Any,
}

impl Gate {
    pub fn check(&self, when: Conditions) -> Result<()> {
        for list in [&self.all, &self.any, &self.not] {
            ensure!(
                list.len() <= Signal::ALL.len(),
                "too many facts in a condition"
            );
            for (index, signal) in list.iter().enumerate() {
                ensure!(
                    !list[..index].contains(signal),
                    "duplicate {signal:?} condition"
                );
            }
        }
        for s in &self.all {
            ensure!(
                !self.not.contains(s) && s.fixed(when) != Some(false),
                "contradictory requirement for {s:?}"
            );
        }
        for s in &self.not {
            ensure!(
                s.fixed(when) != Some(true),
                "contradictory exclusion for {s:?}"
            );
        }
        ensure!(
            self.any.is_empty()
                || self
                    .any
                    .iter()
                    .any(|s| !self.not.contains(s) && s.fixed(when) != Some(false)),
            "no alternative can match"
        );
        Ok(())
    }
    fn blocked(&self, f: Facts) -> Option<Reason> {
        for &s in &self.all {
            match s.read(f) {
                None => return Some(Reason::Missing(s)),
                Some(false) => return Some(Reason::Required(s)),
                _ => {}
            }
        }
        for &s in &self.not {
            match s.read(f) {
                None => return Some(Reason::Missing(s)),
                Some(true) => return Some(Reason::Excluded(s)),
                _ => {}
            }
        }
        if !self.any.is_empty() && !self.any.iter().any(|s| s.read(f) == Some(true)) {
            return Some(
                self.any
                    .iter()
                    .find(|s| s.read(f).is_none())
                    .copied()
                    .map_or(Reason::Any, Reason::Missing),
            );
        }
        None
    }
}

impl Rule {
    /// Returns the first failing test of the winning rule. This must agree
    /// with playback. A local veto never starts an ancestor's animation.
    pub fn blocked(&self, facts: Facts) -> Option<Reason> {
        if self.effect == Effect::None || self.intensity == 0 || self.duration_ms == 0 {
            return Some(Reason::Disabled);
        }
        if !self.when.matches(facts) {
            return Some(Reason::Condition);
        }
        self.gate.as_ref()?.blocked(facts)
    }
}

#[cfg(test)]
#[path = "gates_tests.rs"]
mod tests;
