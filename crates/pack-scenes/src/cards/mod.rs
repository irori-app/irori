//! Closed desktop card vocabulary. No expression evaluator, widget handles,
//! file paths or script execution. The loader validates even unused recipes.
use anyhow::{Context as _, Result, ensure};
use irori_addon_options::identifier;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

macro_rules! choices {
    ($name:ident,$($v:ident),+) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Serialize,Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum $name {$($v),+}
    }
}
choices!(Slot, Grid, List, Shelf, Feature, Details, Game);
choices!(
    Field, Row, Column, Stack, Cover, Title, Developer, Store, Status, Time, Star, Badge, Progress,
    Year, Icon
);
choices!(
    Signal, Installed, Artwork, Played, Favourite, Provider, Developer, Wide, Selected, Focused,
    Year
);
choices!(Param, Reverse, Badges, Accent, Gap);
choices!(Trigger, Focus, Selection, State);
choices!(Corner, TopLeft, TopRight, BottomLeft, BottomRight);
choices!(Role, Primary, Secondary, Accent, Label);
choices!(Shape, Portrait, Square, Wide);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "R: Deserialize<'de>"))]
pub struct Book<R> {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<stage::Layout>,
    pub version: u8,
    pub definitions: BTreeMap<String, Arc<Recipe>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<Slot, Binding>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sequences: BTreeMap<String, R>,
    /// Positions of native, already authorized game_page_section providers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: BTreeMap<String, String>,
}
impl<R> Default for Book<R> {
    fn default() -> Self {
        Self {
            layouts: vec![],
            version: 1,
            definitions: BTreeMap::new(),
            bindings: BTreeMap::new(),
            sequences: BTreeMap::new(),
            sections: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub version: u16,
    pub author: String,
    pub license: String,
    pub root: Part,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Param>,
    #[serde(default)]
    pub defaults: Values,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<Trigger, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub use_id: String,
    #[serde(default)]
    pub values: Values,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Values {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badges: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
}
impl Values {
    pub fn overlay(self, instance: Self) -> Self {
        Self {
            reverse: instance.reverse.or(self.reverse),
            badges: instance.badges.or(self.badges),
            accent: instance.accent.or(self.accent),
            gap: instance.gap.or(self.gap),
        }
    }
    fn validate(self) -> Result<()> {
        ensure!(
            self.gap.is_none_or(|n| (0.0..=2.).contains(&n)),
            "gap must be 0 to 2 rem"
        );
        Ok(())
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct When {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<Signal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<Signal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not: Vec<Signal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<u16>,
}
impl When {
    pub fn test(&self, width: f32, read: impl Fn(Signal) -> bool) -> bool {
        self.below.is_none_or(|n| width < f32::from(n))
            && self.from.is_none_or(|n| width >= f32::from(n))
            && self.all.iter().copied().all(&read)
            && (self.any.is_empty() || self.any.iter().copied().any(&read))
            && !self.not.iter().copied().any(read)
    }
    fn validate(&self) -> Result<()> {
        let range = 1..=512;
        ensure!(
            self.below.is_none_or(|n| range.contains(&n))
                && self.from.is_none_or(|n| range.contains(&n))
                && self.from.zip(self.below).is_none_or(|(a, b)| a < b),
            "invalid width range"
        );
        ensure!(
            self.all.len() + self.any.len() + self.not.len() <= 16,
            "too many conditions"
        );
        ensure!(
            !self.all.iter().any(|s| self.not.contains(s))
                && (self.any.is_empty() || self.any.iter().any(|s| !self.not.contains(s))),
            "contradictory conditions"
        );
        Ok(())
    }
}
fn empty<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<Box<stage::Layer>>,
    pub kind: Field,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Part>,
    #[serde(default, skip_serializing_if = "empty")]
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Corner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_below: Option<u16>,
}
impl Part {
    pub fn leaf(kind: Field) -> Self {
        Self {
            kind,
            layer: None,
            children: vec![],
            when: When::default(),
            role: None,
            shape: None,
            width: None,
            percent: None,
            height: None,
            gap: None,
            inset: None,
            anchor: None,
            x: None,
            y: None,
            stack_below: None,
        }
    }
    pub fn group(kind: Field, children: Vec<Self>) -> Self {
        Self {
            children,
            ..Self::leaf(kind)
        }
    }
    pub fn contains(&self, kind: Field) -> bool {
        self.kind == kind || self.children.iter().any(|c| c.contains(kind))
    }
    fn check(&self, depth: usize, overlay: bool, counts: &mut [usize; 3]) -> Result<()> {
        use Field::*;
        counts[0] += 1;
        counts[1] += usize::from(self.kind == Cover);
        counts[2] += usize::from(self.kind == Badge);
        ensure!(
            depth <= 6 && counts[0] <= 24 && counts[1] <= 1 && counts[2] <= 1,
            "a template allows 24 parts, 6 levels, one cover and one provider badge"
        );
        let group = matches!(self.kind, Row | Column | Stack);
        ensure!(
            group != self.children.is_empty(),
            "only populated groups may have children"
        );
        ensure!(
            self.anchor.is_some() == overlay,
            "each extra stack layer needs an anchor"
        );
        ensure!(
            self.shape.is_none() || self.kind == Cover,
            "shape requires cover"
        );
        ensure!(
            self.stack_below
                .is_none_or(|n| self.kind == Row && (1..=512).contains(&n)),
            "invalid row threshold"
        );
        ensure!(
            self.gap.is_none_or(|n| group && (0.0..=2.).contains(&n))
                && self.inset.is_none_or(|n| (0.0..=2.).contains(&n)),
            "invalid spacing"
        );
        ensure!(
            self.percent
                .is_none_or(|n| (1..=100).contains(&n) && self.width.is_none()),
            "use one width unit"
        );
        ensure!(
            [self.width, self.height]
                .into_iter()
                .flatten()
                .all(|n| (0.5..=100.).contains(&n)),
            "invalid size"
        );
        ensure!(
            [self.x, self.y]
                .into_iter()
                .flatten()
                .all(|n| overlay && (-16.0..=16.).contains(&n)),
            "invalid anchor offset"
        );
        ensure!(
            self.kind != Stack || self.children.len() <= 4,
            "stack allows one base and three overlays"
        );
        if let Some(l) = &self.layer {
            l.check(self, overlay)?;
        }
        self.when.validate()?;
        for (i, p) in self.children.iter().enumerate() {
            p.check(depth + 1, self.kind == Stack && i > 0, counts)
                .with_context(|| format!("children[{i}]"))?;
        }
        Ok(())
    }
}
fn provider(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.split('.').all(identifier)
}
fn label(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 80
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
impl<R> Book<R> {
    pub fn resolve(&self, slot: Slot) -> Option<(&Recipe, Values)> {
        let b = self.bindings.get(&slot)?;
        let r = self.definitions.get(&b.use_id)?;
        Some((r, r.defaults.overlay(b.values)))
    }
    pub fn check(&self, game: bool) -> Result<()> {
        ensure!(
            self.version == 1 && self.definitions.len() <= 16 && self.sequences.len() <= 8,
            "unsupported version or too many definitions"
        );
        ensure!((game||self.sections.is_empty()) && self.sections.iter().all(|(k,v)|matches!(k.as_str(),"first"|"second"|"third")&&provider(v)),"invalid game_page_section");
        ensure!(
            self.layouts.len() <= 12 && (!game || self.layouts.is_empty()),
            "layouts require desktop library and at most 12 rules"
        );
        for layout in &self.layouts {
            layout.check()?;
        }
        let mut count = 0;
        for (key, r) in &self.definitions {
            ensure!(
                identifier(key)
                    && r.version > 0
                    && [r.name.as_str(), &r.author, &r.license]
                        .into_iter()
                        .all(label),
                "invalid component identity {key}"
            );
            ensure!(
                r.provider
                    .as_deref()
                    .is_none_or(|name| name.split_once(':').map_or_else(
                        || provider(name),
                        |(ext, id)| provider(ext) && identifier(id)
                    )),
                "invalid provider in {key}"
            );
            ensure!(
                r.controls.len() <= 4
                    && r.controls.iter().enumerate().all(|(i, c)| !r
                        .controls
                        .iter()
                        .take(i)
                        .any(|p| p == c)),
                "invalid controls in {key}"
            );
            r.defaults
                .validate()
                .with_context(|| format!("definitions.{key}.defaults"))?;
            for name in r.on.values() {
                ensure!(
                    identifier(name) && self.sequences.contains_key(name),
                    "definitions.{key}.on: unknown sequence {name}"
                );
            }
            let mut n = [0; 3];
            r.root
                .check(1, false, &mut n)
                .with_context(|| format!("definitions.{key}.root"))?;
            count += n[0];
        }
        ensure!(count <= 64, "template budget exceeded");
        for (slot, b) in &self.bindings {
            ensure!(
                (*slot == Slot::Game) == game,
                "wrong destination for {slot:?}"
            );
            let r = self
                .definitions
                .get(&b.use_id)
                .with_context(|| format!("bindings.{slot:?}.use_id: missing template"))?;
            let v = b.values;
            v.validate()?;
            for (set, k) in [
                (v.reverse.is_some(), Param::Reverse),
                (v.badges.is_some(), Param::Badges),
                (v.accent.is_some(), Param::Accent),
                (v.gap.is_some(), Param::Gap),
            ] {
                ensure!(
                    !set || r.controls.contains(&k),
                    "bindings.{slot:?}: private option {k:?}"
                );
            }
        }
        Ok(())
    }
    pub fn bind(&mut self, slot: Slot, key: &str) {
        self.bindings.insert(
            slot,
            Binding {
                use_id: key.to_owned(),
                values: Values::default(),
            },
        );
    }
}

pub mod stage;
