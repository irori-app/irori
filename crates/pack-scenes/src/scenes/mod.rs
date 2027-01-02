//! Declarative scene documents. Only host roles are addressable. Loading,
//! reference expansion and validation run before layout, without GPUI or I/O.
pub mod board;
pub mod cards;
pub mod templates;
pub use desktop::{Deck, Legend, Picture, Region};
mod desktop;
pub use desktop::{Art, Dock, Spotlight, Tone, Widget};
mod check;
mod edit;
pub use edit::Edit;
pub mod examples;
mod options;
mod rail;
mod title_links;
pub use options::{Dashboard, LibraryDetails, Options};
pub use rail::{MetricRange, Rail, Spacing, SpacingSpec, WidthControl};
pub use title_links::{NavLink, TitleLinks, TitleZone};
pub mod geometry;
pub mod group;
pub use examples::Preset;
pub mod motion;

use crate::surfaces::Template;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_DEPTH: usize = 6;
pub const MAX_NODES: usize = 64;
pub const MAX_LAYERS: usize = 3;

sparse_fields! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    Conditions {
        below_rem: u16,
        from_rem: u16,
        media: bool,
        installed: bool,
        achievements: bool,
        provider: bool,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub focused: Option<bool>,
    pub selected: Option<bool>,
    pub loading: Option<bool>,
    /// The host viewport is at least 16:9. Unknown is distinct from false.
    pub wide: Option<bool>,
    pub usable_rem: f32,
    pub media: bool,
    pub installed: bool,
    pub achievements: bool,
    pub provider: bool,
    /// None lets the Studio demonstrate all slots. The live game supplies its actual count.
    pub provider_count: Option<usize>,
}

impl Facts {
    pub fn viewport(width: impl Into<f32>, height: impl Into<f32>, rem: impl Into<f32>) -> Self {
        let (width, height, rem) = (width.into(), height.into(), rem.into());
        Self {
            usable_rem: width / rem.max(1.),
            wide: (width > 0. && height > 0.).then_some(width * 9. >= height * 16.),
            ..Default::default()
        }
    }
}

impl Conditions {
    pub fn check(self) -> Result<()> {
        ensure!(
            self.from_rem.unwrap_or(0) < self.below_rem.unwrap_or(513)
                && self.below_rem.is_none_or(|bound| bound <= 512),
            "use an increasing range up to 512 rem"
        );
        Ok(())
    }

    pub fn matches(self, f: Facts) -> bool {
        self.below_rem.is_none_or(|n| f.usable_rem < f32::from(n))
            && self.from_rem.is_none_or(|n| f.usable_rem >= f32::from(n))
            && self.media.is_none_or(|v| v == f.media)
            && self.installed.is_none_or(|v| v == f.installed)
            && self.achievements.is_none_or(|v| v == f.achievements)
            && self.provider.is_none_or(|v| v == f.provider)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockRole {
    Container,
    Decoration,
    Static,
    Interactive,
}

// Every new kind needs an explicit focus policy as well as a stable block ID.
// IDs use kebab-case; the kind in serialized documents uses snake_case.
macro_rules! kinds {
    ($($kind:ident: $id:literal => $role:ident,)+) => {
        /// A list is always one virtualized host role regardless of its item count.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Kind { $($kind,)+ }

        impl Kind {
            pub fn id(self) -> &'static str {
                match self { $(Self::$kind => $id,)+ }
            }

            fn role(self) -> BlockRole {
                match self { $(Self::$kind => BlockRole::$role,)+ }
            }
        }
    };
}

kinds! {
    Row: "row" => Container,
    Column: "column" => Container,
    Grid: "grid" => Container,
    Stack: "stack" => Container,
    Layer: "layer" => Decoration,
    Instance: "instance" => Interactive,
    Banner: "banner" => Decoration,
    Cover: "cover" => Static,
    Title: "title" => Static,
    Logo: "logo" => Decoration,
    Actions: "actions" => Interactive,
    Information: "information" => Interactive,
    Media: "media" => Interactive,
    Achievements: "achievements" => Interactive,
    Extensions: "extensions" => Interactive,
    Hero: "hero" => Interactive,
    ContinuePlaying: "continue-playing" => Interactive,
    Installed: "installed" => Interactive,
    Collections: "collections" => Interactive,
    Cards: "cards" => Interactive,
    Filters: "filters" => Interactive,
    Badges: "badges" => Static,
    Links: "links" => Interactive,
    Shortcuts: "shortcuts" => Interactive,
    Groups: "groups" => Interactive,
    Rows: "rows" => Interactive,
    Notice: "notice" => Static,
    Artwork: "artwork" => Decoration,
    Widget: "widget" => Interactive,
}

impl Kind {
    pub fn container(self) -> bool {
        self.role() == BlockRole::Container
    }

    pub fn decoration(self) -> bool {
        self.role() == BlockRole::Decoration
    }

    pub fn interactive(self) -> bool {
        self.role() == BlockRole::Interactive
    }
}

impl Template {
    pub fn blocks(self) -> &'static [Kind] {
        use Kind::*;
        match self {
            Self::Game => &[
                Banner,
                Cover,
                Title,
                Logo,
                Actions,
                Information,
                Media,
                Achievements,
                Extensions,
            ],
            Self::Home => &[Hero, ContinuePlaying, Installed, Collections, Extensions],
            Self::Library => &[Cards, Filters, Badges, Information],
            Self::Navigation | Self::Menu => &[Links, Shortcuts],
            Self::Settings => &[Groups],
            Self::QuickAccess => &[Rows],
            Self::Achievement => &[Notice, Artwork],
            Self::Launch => &[Artwork, Title],
            Self::Dashboard => &[Information, Rows],
        }
    }

    pub fn essential(self) -> &'static [Kind] {
        use Kind::*;
        match self {
            Self::Game => &[Title, Actions, Information],
            Self::Home => &[Installed],
            Self::Library => &[Cards],
            Self::Navigation | Self::Menu => &[Links],
            Self::Settings => &[Groups],
            Self::QuickAccess => &[Rows],
            Self::Achievement => &[Notice],
            Self::Launch => &[Title],
            Self::Dashboard => &[Information, Rows],
        }
    }

    /// The remaining hosts own focus order and arrange their native slots.
    /// Existing authored hierarchies are still resolved for visibility and motion.
    pub const fn allows_reorder(self) -> bool {
        matches!(self, Self::Game | Self::Home | Self::Dashboard)
    }

    /// A protected filter bar or menu shortcut must remain reachable.
    pub const fn fixed_visibility(self, kind: Kind) -> bool {
        matches!(
            (self, kind),
            (Self::Library, Kind::Filters) | (Self::Menu, Kind::Shortcuts)
        )
    }

    pub fn allows_layer(self) -> bool {
        matches!(self, Self::Game | Self::Home | Self::Launch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Start,
    Center,
    End,
    Stretch,
}

/// Host-owned read-only game facts. A theme cannot choose a field path,
/// evaluate code or select an arbitrary icon, URL or file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    #[default]
    Caption,
    Star,
    Title,
    Installation,
    Achievements,
}

sparse_overlay! {
    /// All dimensions except percentages, grid count, sort order and aspect are in rem.
    /// An absent override means inherit. Explicit false/zero can restore a base value.
    Style {
        hidden: bool,
        order: i8,
        align: Anchor,
        gap: f32,
        inset: f32,
        width_percent: u8,
        min_width: f32,
        max_width: f32,
        height: f32,
        aspect: f32,
        columns: u8,
        stack_below_rem: u16,
        x_percent: u8,
        y_percent: u8,
        pivot_x: u8,
        pivot_y: u8,
        offset_x: f32,
        offset_y: f32,
        shift_x: i8,
        shift_y: i8,
        span: u8,
        grid_row: u8,
        grid_column: u8,
        row_span: u8,
        cell_min: f32,
        pin_banner: bool,
        badge: Badge,
        tone: Tone,
        rounding: u8,
        stroke: u8,
        title_links: TitleLinks,
        dock: Dock,
        spotlight: Spotlight,
        art: Art,
        widget: Widget,
        deck: Deck,
        region: Region,
        picture: Picture,
        legend: Legend,
        mirror: bool,
        search_first: bool,
        separate: bool,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    pub when: Conditions,
    pub style: Style,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    v == &T::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "is_default")]
    pub style: Style,
    #[serde(default, skip_serializing_if = "is_default")]
    pub when: Conditions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fills: BTreeMap<String, Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

impl Node {
    pub fn new(id: impl Into<String>, kind: Kind) -> Self {
        Self {
            id: id.into(),
            kind,
            style: Style::default(),
            when: Conditions::default(),
            variants: Vec::new(),
            children: Vec::new(),
            component: None,
            fills: BTreeMap::new(),
            caption: None,
        }
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(id))
        }
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id == id {
            Some(self)
        } else {
            self.children.iter_mut().find_map(|n| n.find_mut(id))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub version: u16,
    pub license: String,
    pub credits: String,
    pub root: Node,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub version: u8,
    pub root: Node,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Component>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widgets: Option<std::sync::Arc<irori_settings_schema::settings::widgets::Panel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards: Option<std::sync::Arc<templates::Templates>>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub options: Options,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition: Option<Composition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition_v2: Option<crate::v2::CompositionV2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<motion::Motion>,
}

pub type Project = BTreeMap<String, Scene>;

/// Flat IDs are unique after expansion. This immutable result can be shared
/// by the native renderer and the Studio without cloning any artwork.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub widgets: Option<std::sync::Arc<irori_settings_schema::settings::widgets::Panel>>,
    pub cards: Option<std::sync::Arc<templates::Templates>>,
    pub options: Options,
    pub template: Template,
    pub root: Option<Node>,
    pub v2: Option<std::sync::Arc<crate::v2::PreparedV2>>,
    pub motion: Option<motion::Motion>,
}

/// Decode only compact raster resources. Never resolve a path supplied by a widget.
pub fn widget_png(encoded: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    if encoded.is_empty() || encoded.len() > 12288 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) || bytes.windows(4).any(|b| b == b"acTL")
    {
        return None;
    }
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    Some(bytes)
}
