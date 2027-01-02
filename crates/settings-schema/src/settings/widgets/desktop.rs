use super::*;

macro_rules! choices {
    ($name:ident, $first:ident $(, $item:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum $name { #[default] $first, $($item),* }
    };
}
mod shelf;
mod stage;
pub use shelf::*;
pub use stage::*;
choices!(
    Filter, All, Installed, Favourites, Unplayed, Category, Store, Recent, MostPlayed
);
choices!(Finish, Plain, Accent, Outline);
choices!(Order, Library, Minutes, Recent, Achievements, Title);
choices!(Action, Details, Stats, Select, Next, Inspect, Toggle);
choices!(Zone, Top, Bottom, Left, Right, Sidebar, Game, Banner, Home);
choices!(Frame, Off, Platform, Installed, Logo, Gradient);
choices!(Fit, Cover, Contain, Fill);
choices!(GameImage, Auto, Cover, Banner, Square, Logo, Icon, Text);
choices!(IconScale, Medium, Small, Large);

/// Missing artwork settings keep the original behavior and wire format.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Images {
    pub source: GameImage,
    pub size: IconScale,
    pub transparent: bool,
    pub cover_fallback: bool,
    pub title: bool,
    pub slots: std::collections::BTreeMap<String, GameImage>,
}
impl Images {
    pub fn resolve(&self, slot: &str, name: Option<&str>, local: Option<GameImage>) -> GameImage {
        local
            .or_else(|| name.and_then(|n| self.slots.get(n).copied()))
            .or_else(|| self.slots.get(slot).copied())
            .unwrap_or(self.source)
    }
}

choices!(Anchor, Auto, Top, Center, Bottom, Left, Right);
choices!(Trigger, Center, Left, Right, Sidebar, Bottom);
choices!(Look, Standard, Icon, Compact, Expanded);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<GameImage>,
    pub zone: Zone,
    pub page: u8,
    pub folder: String,
    pub cell: Option<u8>,
    pub height: u8,
    pub locked: bool,
    pub frame: Frame,
    pub fit: Fit,
    pub motion: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            image: None,
            zone: Zone::Top,
            page: 0,
            folder: String::new(),
            cell: None,
            height: 1,
            locked: false,
            frame: Frame::Off,
            fit: Fit::Cover,
            motion: false,
        }
    }
}
impl Layout {
    pub fn valid(&self) -> bool {
        self.cell.is_none_or(|c| c < 36)
            && (1..=3).contains(&self.height)
            && self.page < 6
            && label(&self.folder, 32)
    }
}
fn label(value: &str, n: usize) -> bool {
    value.chars().count() <= n && !value.chars().any(char::is_control)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Search {
    pub trigger: Trigger,
    pub look: Look,
    pub anchor: Anchor,
    pub width: u8,
    pub height: u8,
    pub results: u8,
    pub lines: u8,
    pub preview: bool,
    pub outline: bool,
    pub clear: bool,
}
impl Default for Search {
    fn default() -> Self {
        Self {
            trigger: Trigger::Center,
            look: Look::Standard,
            anchor: Anchor::Auto,
            width: 24,
            height: 20,
            results: 0,
            lines: 0,
            preview: true,
            outline: true,
            clear: false,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Desk {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Box<Stage>>,
    #[serde(skip_serializing_if = "is_default")]
    pub shelf: Shelf,
    #[serde(skip_serializing_if = "is_default")]
    pub images: Images,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kit: Option<Box<Kit>>,
    pub grid: bool,
    pub vertical: bool,
    pub pages: Vec<String>,
    pub search: Search,
    pub frames: std::collections::BTreeMap<String, Frame>,
}
impl Desk {
    pub fn valid(&self) -> bool {
        let p = self.search;
        if !self.kit.as_deref().is_none_or(Kit::valid) {
            return false;
        }
        self.stage.as_deref().is_none_or(Stage::valid)
            && self
                .shelf
                .console
                .is_none_or(|c| (2..=6).contains(&c.columns) && c.banner_span <= c.columns)
            && self.shelf.gap <= 4
            && self.shelf.transition.is_none_or(Transition::valid)
            && self.shelf.radius <= 6
            && self.shelf.matte <= 4
            && (8..=52).contains(&p.width)
            && (16..=24).contains(&p.height)
            && (p.results == 0 || (24..=68).contains(&p.results))
            && (p.lines == 0 || (12..=36).contains(&p.lines))
            && self.pages.len() <= 6
            && self.pages.iter().all(|v| label(v, 32))
            && self.images.slots.len() <= 32
            && self.images.slots.keys().all(|k| identifier(k))
            && self.frames.len() <= 32
            && self.frames.keys().all(|v| label(v, 128))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub desk: Desk,
    pub rows: u8,
    pub tiles: Vec<Tile>,
}
impl Panel {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            desk: self.desk.clone(),
            rows: self.rows,
            tiles: self.tiles.clone(),
        }
    }
    pub fn restore(&mut self, s: Snapshot) {
        self.desk = s.desk;
        self.rows = s.rows;
        self.tiles = s.tiles;
    }
    pub fn in_zone(&self, z: Zone) -> bool {
        self.tiles
            .iter()
            .any(|t| t.layout.zone == z && t.mount().is_empty())
    }
}

pub type View = (
    std::sync::Arc<Panel>,
    Zone,
    Option<std::sync::Arc<irori_core::GameInfo>>,
);
