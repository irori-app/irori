//! Evaluate desktop queries and three-way overrides outside the settings reader.
use irori_core::settings::widgets::*;
mod inherit;
pub use inherit::Inheritance;
#[derive(Default)]
pub struct Facts<'a> {
    pub installed: bool,
    pub favourite: bool,
    pub played: bool,
    pub genres: &'a [String],
    pub store: &'a str,
    pub idle_days: Option<u64>,
    pub minutes: u64,
    pub achievements: Option<u16>,
}

trait Match {
    fn matches(&self, f: &Facts<'_>, k: Option<&Kit>) -> bool;
}
impl Match for Predicate {
    fn matches(&self, f: &Facts<'_>, k: Option<&Kit>) -> bool {
        self.installed.is_none_or(|v| v == f.installed)
            && self.favourite.is_none_or(|v| v == f.favourite)
            && self.played.is_none_or(|v| v == f.played)
            && self
                .genre
                .as_ref()
                .is_none_or(|g| f.genres.iter().any(|v| v.eq_ignore_ascii_case(g)))
            && self
                .store
                .as_ref()
                .is_none_or(|s| f.store.eq_ignore_ascii_case(s))
            && self.idle_days.as_ref().is_none_or(|n| {
                f.idle_days
                    .zip(n.get(k))
                    .is_some_and(|(v, n)| v >= u64::from(n))
            })
            && self
                .minutes_min
                .as_ref()
                .is_none_or(|n| n.get(k).is_some_and(|v| f.minutes >= u64::from(v)))
            && self
                .achievements_min
                .as_ref()
                .is_none_or(|n| f.achievements.zip(n.get(k)).is_some_and(|(v, n)| v >= n))
            && self
                .achievements_max
                .as_ref()
                .is_none_or(|n| f.achievements.zip(n.get(k)).is_some_and(|(v, n)| v <= n))
    }
}

pub trait Evaluate {
    fn trophies(&self) -> bool;
    fn resolved(&self, k: Option<&Kit>) -> bool;
    fn accepts(&self, f: &Facts<'_>, k: Option<&Kit>) -> bool;
}
impl Evaluate for Query {
    fn trophies(&self) -> bool {
        self.order == Order::Achievements
            || self
                .predicates()
                .any(|p| p.achievements_min.is_some() || p.achievements_max.is_some())
    }
    fn resolved(&self, k: Option<&Kit>) -> bool {
        self.predicates().all(|p| {
            p.amounts().all(|a| a.get(k).is_some())
                && p.achievements_min
                    .iter()
                    .chain(p.achievements_max.iter())
                    .all(|v| v.get(k).is_some_and(|n| n <= 100))
                && p.achievements_min
                    .as_ref()
                    .and_then(|a| a.get(k))
                    .unwrap_or_default()
                    <= p.achievements_max
                        .as_ref()
                        .and_then(|a| a.get(k))
                        .unwrap_or(100)
        })
    }
    fn accepts(&self, f: &Facts<'_>, k: Option<&Kit>) -> bool {
        self.all.matches(f, k)
            && (self.any.is_empty() || self.any.iter().any(|p| p.matches(f, k)))
            && !self.exclude.iter().any(|p| p.matches(f, k))
    }
}

pub trait Progress {
    fn trophies(&self) -> bool;
}
impl Progress for Binding {
    fn trophies(&self) -> bool {
        self.bar
            || self.format.contains("{achievements}")
            || self.query.as_ref().is_some_and(Evaluate::trophies)
    }
}

trait Parameter {
    fn get(&self, k: Option<&Kit>) -> Option<u16>;
}
impl Parameter for Amount {
    fn get(&self, k: Option<&Kit>) -> Option<u16> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Param(s) => k?.params.get(s).copied(),
        }
    }
}

/// Only the resolved choice travels to the renderer. Keep the per-theme map shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageSpec {
    pub source: GameImage,
    pub size: IconScale,
    pub transparent: bool,
    pub cover_fallback: bool,
    pub title: bool,
}
impl ImageSpec {
    pub fn for_slot(
        images: &Images,
        slot: &str,
        recipe: Option<&str>,
        local: Option<GameImage>,
    ) -> Self {
        Self {
            source: images.resolve(slot, recipe, local),
            size: images.size,
            transparent: images.transparent,
            cover_fallback: images.cover_fallback,
            title: images.title,
        }
    }
}
