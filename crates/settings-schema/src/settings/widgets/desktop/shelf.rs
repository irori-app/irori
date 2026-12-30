use super::*;
// Optional desktop composition. Only the recipe travels with a pack.
// Placements, game identifiers and imported art belong to the local profile.

choices!(Recipe, Classic, Icons, Panel);
choices!(Effect, Outline, Zoom, Glow, Lift, Swing);
choices!(Playback, Inherit, Still, Hover, Focus, Visible);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shelf {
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
