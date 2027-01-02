use super::*;
// Optional desktop composition. Only the recipe travels with a pack.
// Placements, game identifiers and imported art belong to the local profile.

choices!(CardFormat, Auto, Square, Portrait, Wide, Hero, Round, Large);
impl CardFormat {
    pub fn cells(self) -> (usize, usize) {
        match self {
            Self::Portrait => (1, 2),
            Self::Wide => (2, 1),
            Self::Hero => (3, 2),
            Self::Large => (2, 2),
            _ => (1, 1),
        }
    }
}
choices!(Recipe, Classic, Icons, Panel);
choices!(Effect, Outline, Zoom, Glow, Lift, Swing);
choices!(Playback, Inherit, Still, Hover, Focus, Visible);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConsoleStyle {
    pub columns: u8,
    pub dots: bool,
    pub raised: bool,
    pub halo: bool,
    pub immersive: bool,
    pub social_header: bool,
    pub compact_player: bool,
    pub resume_icon: bool,
    pub banner_span: u8,
}
impl Default for ConsoleStyle {
    fn default() -> Self {
        Self {
            columns: 4,
            dots: false,
            raised: false,
            halo: false,
            immersive: false,
            social_header: false,
            compact_player: false,
            resume_icon: false,
            banner_span: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shelf {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console: Option<ConsoleStyle>,
    #[serde(skip_serializing_if = "is_default")]
    pub transition: Option<Transition>,
    #[serde(skip_serializing_if = "is_default")]
    pub on_hover: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub format: CardFormat,
    #[serde(skip_serializing_if = "is_default")]
    pub artwork: GameImage,
    #[serde(skip_serializing_if = "is_default")]
    pub installed: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub matte: u8,
    pub recipe: Recipe,
    pub effect: Effect,
    pub playback: Playback,
    pub gap: u8,
    pub radius: u8,
    pub titles: bool,
    pub tint: bool,
    pub highlights: bool,
    pub economy: bool,
}

impl Default for Shelf {
    fn default() -> Self {
        Self {
            console: None,
            transition: None,
            on_hover: false,
            format: CardFormat::Auto,
            artwork: GameImage::Auto,
            installed: false,
            matte: 0,
            recipe: Recipe::Classic,
            effect: Effect::Outline,
            playback: Playback::Inherit,
            gap: 2,
            radius: 3,
            titles: false,
            tint: false,
            highlights: true,
            economy: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    pub icons: Vec<Place>,
    pub panel: Vec<Place>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub item: Item,
    pub folder: String,
    pub cell: u16,
    pub size: u8,
    pub art: String,
    pub target: String,
    pub crop: bool,
    pub play: Playback,
    pub stats: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Game(String),
    Folder(String),
    Widget(String),
    #[default]
    Space,
    Media,
}
