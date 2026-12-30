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
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    All,
    Installed,
    Favourites,
    Unplayed,
    Category,
    Store,
    Recent,
    MostPlayed,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    #[default]
    Plain,
    Accent,
    Outline,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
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
    pub parts: Vec<Part>,
    #[serde(default)]
    pub finish: Finish,
    pub span: u8,
}
impl Tile {
    pub fn new(source: Source) -> Self {
        Self {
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
        (1..=3).contains(&self.span)
            && (1..=PARTS).contains(&self.parts.len())
            && self
                .parts
                .iter()
                .all(|p| label(&p.title, 48) && label(&p.value, 128))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "Document")]
pub struct Panel {
    pub version: u8,
    pub tiles: Vec<Tile>,
    pub rows: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    tiles: Vec<Tile>,
    rows: u8,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            version: 1,
            tiles: Vec::new(),
            rows: 1,
        }
    }
}
impl Panel {
    pub fn valid(&self) -> bool {
        self.version == 1
            && self.tiles.len() <= LIMIT
            && (1..=3).contains(&self.rows)
            && self.tiles.iter().all(Tile::valid)
    }
}
impl TryFrom<Document> for Panel {
    type Error = &'static str;
    fn try_from(d: Document) -> Result<Self, Self::Error> {
        let p = Self {
            version: d.version,
            tiles: d.tiles,
            rows: d.rows,
        };
        p.valid().then_some(p).ok_or("invalid desktop widget panel")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_bounds() {
        let mut p = Panel {
            tiles: vec![Tile::new(Source::Activity); LIMIT],
            ..Default::default()
        };
        let read = |p: &Panel| serde_json::from_value::<Panel>(serde_json::to_value(p).unwrap());
        assert_eq!(read(&p).unwrap(), p);
        p.tiles.push(Tile::new(Source::News));
        assert!(read(&p).is_err());
        p.tiles.pop();
        p.tiles[0].parts = vec![Part::new(Source::Text); PARTS + 1];
        assert!(read(&p).is_err());
        p.tiles[0].parts.truncate(1);
        p.tiles[0].parts[0].value = "x".repeat(129);
        assert!(read(&p).is_err());
    }
    #[test]
    fn unknown_actions_do_not_poison_the_profile() {
        let bad = serde_json::json!({"version":1,"rows":1,"tiles":[{"span":1,"parts":[{"source":"pin","command":"ignored"}]}]});
        assert!(serde_json::from_value::<Panel>(bad.clone()).is_err());
        let ui = serde_json::from_value::<crate::settings::UiPrefs>(
            serde_json::json!({"libraryWidgets":bad,"fontSize":19}),
        )
        .unwrap();
        assert_eq!(ui.font_size, 19.);
        assert!(ui.library_widgets.is_none());
    }
}
