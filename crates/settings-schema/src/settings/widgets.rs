//! A small data-only dashboard shared by desktop theme packs and local settings.
//! Sources select existing data. There is no path, general URL or executable action.
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 12;
pub const PARTS: usize = 3;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Resume,
    Pin,
    Random,
    Shelf,
    Count,
    Playtime,
    Activity,
    Achievements,
    Retro,
    Downloads,
    News,
    Text,
    Picture,
    Clock,
    Extension,
    Selection,
    Rediscover,
    Latest,
    Media,
    Decor,
    Slideshow,
    Music,
    Friends,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Box<Binding>>,
    pub source: Source,
    #[serde(default)]
    pub filter: Filter,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub hide_empty: bool,
}
impl Part {
    pub fn new(source: Source) -> Self {
        Self {
            binding: None,
            source,
            filter: Filter::All,
            value: String::new(),
            title: String::new(),
            hide_empty: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub layout: Layout,
    pub parts: Vec<Part>,
    #[serde(default)]
    pub finish: Finish,
    pub span: u8,
}
impl Tile {
    pub fn new(source: Source) -> Self {
        Self {
            id: String::new(),
            layout: Layout::default(),
            parts: vec![Part::new(source)],
            finish: Finish::Plain,
            span: if matches!(source, Source::Shelf | Source::Extension) {
                2
            } else {
                1
            },
        }
    }
    pub fn valid(&self) -> bool {
        let label = |s: &str, max| s.chars().count() <= max && !s.chars().any(char::is_control);
        (self.id.is_empty() || identifier(&self.id))
            && self.layout.valid()
            && (1..=3).contains(&self.span)
            && (1..=PARTS).contains(&self.parts.len())
            && self.parts.iter().all(|p| {
                label(&p.title, 48)
                    && label(&p.value, 128)
                    && p.binding.as_deref().is_none_or(Binding::valid)
            })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "Document")]
pub struct Panel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Box<Snapshot>>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub desk: Desk,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<Snapshot>,
    pub version: u8,
    pub tiles: Vec<Tile>,
    pub rows: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    base: Option<Box<Snapshot>>,
    #[serde(default)]
    desk: Desk,
    #[serde(default)]
    snapshots: Vec<Snapshot>,
    version: u8,
    tiles: Vec<Tile>,
    rows: u8,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            base: None,
            version: 1,
            desk: Desk::default(),
            snapshots: vec![],
            tiles: Vec::new(),
            rows: 1,
        }
    }
}
impl Panel {
    pub fn valid(&self) -> bool {
        self.version == 1
            && self.desk.valid()
            && self.snapshots.len() <= 3
            && self.snapshots.iter().chain(self.base.as_deref()).all(|s| {
                s.tiles.len() <= LIMIT
                    && s.tiles.iter().all(Tile::valid)
                    && s.desk.valid()
                    && (1..=3).contains(&s.rows)
            })
            && self.tiles.len() <= LIMIT
            && unique(&self.tiles)
            && (1..=3).contains(&self.rows)
            && self.tiles.iter().all(Tile::valid)
    }
}
impl TryFrom<Document> for Panel {
    type Error = &'static str;
    fn try_from(d: Document) -> Result<Self, Self::Error> {
        let p = Self {
            base: d.base,
            version: d.version,
            desk: d.desk,
            snapshots: d.snapshots,
            tiles: d.tiles,
            rows: d.rows,
        };
        p.valid().then_some(p).ok_or("invalid desktop widget panel")
    }
}

mod author;
pub mod evaluation;
pub use author::*;
mod desktop;
pub use desktop::*;
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

#[cfg(test)]
mod tests;
