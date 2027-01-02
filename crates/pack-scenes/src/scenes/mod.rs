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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Conditions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below_rem: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_rem: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub achievements: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<bool>,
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

/// A list is always one virtualized host role regardless of its item count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Row,
    Column,
    Grid,
    Stack,
    Layer,
    Instance,
    Banner,
    Cover,
    Title,
    Logo,
    Actions,
    Information,
    Media,
    Achievements,
    Extensions,
    Hero,
    ContinuePlaying,
    Installed,
    Collections,
    Cards,
    Filters,
    Badges,
    Links,
    Shortcuts,
    Groups,
    Rows,
    Notice,
    Artwork,
    Widget,
}

impl Kind {
    pub fn container(self) -> bool {
        matches!(self, Self::Row | Self::Column | Self::Grid | Self::Stack)
    }

    pub fn decoration(self) -> bool {
        matches!(
            self,
            Self::Layer | Self::Banner | Self::Logo | Self::Artwork
        )
    }

    pub fn interactive(self) -> bool {
        !self.container()
            && !self.decoration()
            && !matches!(
                self,
                Self::Title | Self::Notice | Self::Badges | Self::Cover
            )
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

/// All dimensions except percentages, grid count, sort order and aspect are in rem.
/// An absent override means inherit. Explicit false/zero can restore a base value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Anchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack_below_rem: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot_x: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot_y: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_x: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_y: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_row: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_column: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_span: Option<u8>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_min: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_banner: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounding: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_links: Option<TitleLinks>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock: Option<Dock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spotlight: Option<Spotlight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<Art>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widget: Option<Widget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck: Option<Deck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legend: Option<Legend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirror: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_first: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separate: Option<bool>,
}

impl Style {
    pub fn overlay(self, next: Self) -> Self {
        Self {
            hidden: next.hidden.or(self.hidden),
            order: next.order.or(self.order),
            align: next.align.or(self.align),
            gap: next.gap.or(self.gap),
            inset: next.inset.or(self.inset),
            width_percent: next.width_percent.or(self.width_percent),
            min_width: next.min_width.or(self.min_width),
            max_width: next.max_width.or(self.max_width),
            height: next.height.or(self.height),
            aspect: next.aspect.or(self.aspect),
            columns: next.columns.or(self.columns),
            stack_below_rem: next.stack_below_rem.or(self.stack_below_rem),
            x_percent: next.x_percent.or(self.x_percent),
            y_percent: next.y_percent.or(self.y_percent),
            pivot_x: next.pivot_x.or(self.pivot_x),
            pivot_y: next.pivot_y.or(self.pivot_y),
            offset_x: next.offset_x.or(self.offset_x),
            offset_y: next.offset_y.or(self.offset_y),
            shift_x: next.shift_x.or(self.shift_x),
            shift_y: next.shift_y.or(self.shift_y),
            span: next.span.or(self.span),
            grid_row: next.grid_row.or(self.grid_row),
            grid_column: next.grid_column.or(self.grid_column),
            row_span: next.row_span.or(self.row_span),

            cell_min: next.cell_min.or(self.cell_min),
            pin_banner: next.pin_banner.or(self.pin_banner),
            badge: next.badge.or(self.badge),
            tone: next.tone.or(self.tone),
            rounding: next.rounding.or(self.rounding),
            stroke: next.stroke.or(self.stroke),
            title_links: next.title_links.or(self.title_links),
            dock: next.dock.or(self.dock),
            spotlight: next.spotlight.or(self.spotlight),
            art: next.art.or(self.art),
            widget: next.widget.or(self.widget),
            deck: next.deck.or(self.deck),
            region: next.region.or(self.region),
            picture: next.picture.or(self.picture),
            legend: next.legend.or(self.legend),
            mirror: next.mirror.or(self.mirror),
            search_first: next.search_first.or(self.search_first),
            separate: next.separate.or(self.separate),
        }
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
