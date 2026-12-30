//! Optional, data-only desktop authoring. All lists and display lengths are bounded.
use super::*;
use std::collections::BTreeMap;
pub(super) fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn text(s: &str) -> bool {
    s.chars().count() <= 180 && !s.chars().any(char::is_control)
}
pub(super) fn unique(tiles: &[Tile]) -> bool {
    tiles
        .iter()
        .enumerate()
        .all(|(i, t)| t.id.is_empty() || !tiles.iter().take(i).any(|v| v.id == t.id))
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Kit {
    pub namespace: String,
    pub params: BTreeMap<String, u16>,
    pub styles: BTreeMap<String, Decoration>,
    pub labels: BTreeMap<String, BTreeMap<String, String>>,
    pub components: BTreeMap<String, String>,
}
impl Kit {
    pub(super) fn valid(&self) -> bool {
        identifier(&self.namespace)
            && self.params.len() <= 24
            && self.styles.len() <= 16
            && self.labels.len() <= 24
            && self.components.len() <= 32
            && self
                .params
                .keys()
                .chain(self.styles.keys())
                .chain(self.labels.keys())
                .chain(self.components.keys())
                .chain(self.components.values())
                .all(|s| identifier(s))
            && self.labels.values().all(|l| {
                l.contains_key("en")
                    && l.len() <= 20
                    && l.iter().all(|(k, v)| identifier(k) && text(v))
            })
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Decoration {
    pub frame: Frame,
    pub fit: Fit,
    pub finish: Finish,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Amount {
    Number(u16),
    Param(String),
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Predicate {
    pub installed: Option<bool>,
    pub favourite: Option<bool>,
    pub played: Option<bool>,
    pub genre: Option<String>,
    pub store: Option<String>,
    pub idle_days: Option<Amount>,
    pub minutes_min: Option<Amount>,
    pub achievements_min: Option<Amount>,
    pub achievements_max: Option<Amount>,
}
impl Predicate {
    fn valid(&self) -> bool {
        self.genre
            .iter()
            .chain(self.store.iter())
            .all(|s| !s.is_empty() && text(s))
            && self.amounts().all(|a| match a {
                Amount::Param(k) => identifier(k),
                _ => true,
            })
    }
    pub fn amounts(&self) -> impl Iterator<Item = &Amount> {
        [
            &self.idle_days,
            &self.minutes_min,
            &self.achievements_min,
            &self.achievements_max,
        ]
        .into_iter()
        .flatten()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub all: Predicate,
    pub any: Vec<Predicate>,
    pub exclude: Vec<Predicate>,
    pub order: Order,
    pub limit: Option<u8>,
}
impl Query {
    pub fn predicates(&self) -> impl Iterator<Item = &Predicate> {
        std::iter::once(&self.all)
            .chain(&self.any)
            .chain(&self.exclude)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Binding {
    pub query: Option<Query>,
    pub template: String,
    pub format: String,
    pub empty: String,
    pub loading: String,
    pub unavailable: String,
    pub style: String,
    pub mount: String,
    pub label: String,
    pub focus: bool,
    pub follow: bool,
    pub click: Action,
    pub bar: bool,
    pub series: bool,
    pub png: String,
    pub min_rem: u16,
    pub max_rem: u16,
}
impl Binding {
    pub(super) fn valid(&self) -> bool {
        [&self.template, &self.style, &self.mount, &self.label]
            .iter()
            .all(|s| s.is_empty() || identifier(s))
            && [&self.format, &self.empty, &self.loading, &self.unavailable]
                .iter()
                .all(|s| text(s))
            && self.png.len() <= 12288
            && self.png.is_ascii()
            && (self.max_rem == 0 || self.max_rem >= self.min_rem)
            && self.query.as_ref().is_none_or(|q| {
                q.limit.is_none_or(|v| (1..=6).contains(&v))
                    && q.any.len() + q.exclude.len() <= 8
                    && q.predicates().all(Predicate::valid)
            })
    }
}
impl Tile {
    pub fn mount(&self) -> &str {
        self.parts
            .first()
            .and_then(|p| p.binding.as_deref())
            .map_or("", |b| &b.mount)
    }
}
