//! Freeform `composition.version: 2` scene IR and deterministic validator.
//!
//! Removes the v1 `Pane::Collection >= 40% x 40%` visibility lock while
//! preserving bounded structural caps (`MAX_NODES_V2`, `MAX_DEPTH_V2`,
//! `MAX_LAYERS_V2`, `MAX_WALK_STEPS_V2`) and safe shell escape invariants.

mod compile;
pub mod expr;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::surfaces::valid_id;
pub use expr::{
    BoundValue, EvalContext, Expr, FieldRef, GameBinding, LibraryBinding, MAX_STATE_KEYS,
    SceneState, SessionBinding, StateAction, StateDecl, StateValue,
};

pub const COMPOSITION_VERSION_V2: u8 = 2;
pub const MAX_NODES_V2: usize = 256;
pub const MAX_DEPTH_V2: usize = 12;
pub const MAX_LAYERS_V2: usize = 8;
pub const MAX_WALK_STEPS_V2: usize = 2048;
pub const MAX_GRID_TRACKS: usize = 16;
pub const MAX_VARIANTS_PER_NODE: usize = 16;

/// Pointer-event routing for HUD overlays over artwork/video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerEvents {
    #[default]
    Auto,
    Passthrough,
}

/// Active input mode predicate for responsive desktop + 10-foot scenes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    Pointer,
    Gamepad,
}

/// Gradient mask applied over artwork/layers in a `Stack`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientMask {
    None,
    BottomHeavy,
    TopHeavy,
    LeftHeavy,
    RightHeavy,
    RadialVignette,
}

/// Anchor placement inside a `Stack` layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    Fill,
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// Explicit inset offsets in `rem` inside a `Stack` layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_rem: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_rem: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom_rem: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_rem: Option<f32>,
}

impl Inset {
    fn check(self) -> Result<()> {
        for v in [self.top_rem, self.right_rem, self.bottom_rem, self.left_rem]
            .into_iter()
            .flatten()
        {
            ensure!(
                v.is_finite() && (-64.0..=256.0).contains(&v),
                "inset offset must be within -64..=256 rem"
            );
        }
        Ok(())
    }
}

/// Taffy-compatible Grid track specification (`fr`, `rem`, `%`, `auto`, `minmax`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "snake_case", deny_unknown_fields)]
pub enum GridTrack {
    Fr { value: f32 },
    Rem { value: f32 },
    Percent { value: f32 },
    Auto,
    MinMax { min_rem: f32, max_fr: f32 },
}

impl GridTrack {
    fn check(&self) -> Result<()> {
        match *self {
            Self::Fr { value } => {
                ensure!(
                    value.is_finite() && (0.1..=64.0).contains(&value),
                    "fr track out of range"
                );
            }
            Self::Rem { value } => {
                ensure!(
                    value.is_finite() && (0.5..=256.0).contains(&value),
                    "rem track out of range"
                );
            }
            Self::Percent { value } => {
                ensure!(
                    value.is_finite() && (1.0..=100.0).contains(&value),
                    "percent track out of range"
                );
            }
            Self::Auto => {}
            Self::MinMax { min_rem, max_fr } => {
                ensure!(
                    min_rem.is_finite() && (0.5..=256.0).contains(&min_rem),
                    "minmax min_rem out of range"
                );
                ensure!(
                    max_fr.is_finite() && (0.1..=64.0).contains(&max_fr),
                    "minmax max_fr out of range"
                );
            }
        }
        Ok(())
    }
}

/// Collection source backing `VirtualGrid`, `VirtualList`, `VirtualRail`, and `VirtualOrbit`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CollectionQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_collection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension_provider: Option<String>,
}

impl CollectionQuery {
    fn check(&self) -> Result<()> {
        if let Some(src) = &self.source {
            ensure!(
                matches!(
                    src.as_str(),
                    "filtered_library"
                        | "all_games"
                        | "installed"
                        | "favourites"
                        | "recent"
                        | "continue_playing"
                        | "collection"
                        | "platform"
                        | "tag"
                        | "extension"
                ),
                "unsupported collection query source `{src}`"
            );
        }
        if let Some(sort) = &self.sort {
            ensure!(
                matches!(
                    sort.as_str(),
                    "title"
                        | "recent_then_title"
                        | "playtime_desc"
                        | "release_year_desc"
                        | "critic_score_desc"
                        | "added_desc"
                ),
                "unsupported collection query sort `{sort}`"
            );
        }
        Ok(())
    }
}

/// Virtualized Orbit / Coverflow / Arc configuration (unbounded library slice).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrbitConfig {
    pub visible: u8,
    pub follow_selection: bool,
    pub curve: OrbitCurve,
    pub card_width_rem: f32,
    pub card_height_rem: f32,
    pub focus_scale: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbitCurve {
    #[default]
    Arc,
    Wheel,
    Coverflow,
    Ribbon,
}

impl Default for OrbitConfig {
    fn default() -> Self {
        Self {
            visible: 9,
            follow_selection: true,
            curve: OrbitCurve::Arc,
            card_width_rem: 9.5,
            card_height_rem: 13.5,
            focus_scale: 1.18,
        }
    }
}

impl OrbitConfig {
    fn check(self) -> Result<()> {
        ensure!(
            (3..=21).contains(&self.visible),
            "orbit.visible must be 3..=21"
        );
        ensure!(
            self.card_width_rem.is_finite() && (4.0..=32.0).contains(&self.card_width_rem),
            "orbit.card_width_rem out of range"
        );
        ensure!(
            self.card_height_rem.is_finite() && (4.0..=32.0).contains(&self.card_height_rem),
            "orbit.card_height_rem out of range"
        );
        ensure!(
            self.focus_scale.is_finite() && (1.0..=1.6).contains(&self.focus_scale),
            "orbit.focus_scale must be 1.0..=1.6"
        );
        Ok(())
    }
}

/// On-demand full-library drawer (`toggle_all_games`) for wheel/orbit/hero layouts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawerSpec {
    pub id: String,
    #[serde(default = "default_drawer_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_label_key: Option<String>,
}

fn default_drawer_kind() -> String {
    "virtual_grid".to_string()
}

impl DrawerSpec {
    fn check(&self) -> Result<()> {
        ensure!(valid_id(&self.id), "drawer.id `{}` is invalid", self.id);
        ensure!(
            matches!(self.kind.as_str(), "virtual_grid" | "virtual_list"),
            "drawer.kind must be `virtual_grid` or `virtual_list`"
        );
        Ok(())
    }
}

/// Named extension UI slot embedded anywhere in a v2 scene tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionSlotSpec {
    pub provider: String,
    pub slot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_text: Option<String>,
}

impl ExtensionSlotSpec {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.provider.is_empty()
                && self.provider.len() <= 64
                && self.provider.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'-' | b'_')),
            "extension_slot.provider `{}` is invalid",
            self.provider
        );
        ensure!(
            !self.slot.is_empty()
                && self.slot.len() <= 48
                && self.slot.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'.' | b'-')),
            "extension_slot.slot `{}` is invalid",
            self.slot
        );
        Ok(())
    }
}

/// Optional explicit 2D gamepad/keyboard focus overrides between scene node IDs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FocusNeighbors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub down: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<String>,
}

/// Reactive style/visibility override applied when interaction, viewport,
/// input mode, or expression predicates match.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VariantRule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hovered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_rem: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below_rem: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect_min: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_mode: Option<InputMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_rem: Option<f32>,
}

/// Runtime interaction + viewport state passed when matching `VariantRule`s.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VariantFacts {
    pub focused: bool,
    pub hovered: bool,
    pub selected: bool,
    pub running: bool,
    pub installed: bool,
    pub usable_rem: f32,
    pub aspect: f32,
    pub input_mode: Option<InputMode>,
}

/// Pre-compiled variant rule (`when` parsed once at pack load).
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledVariant {
    pub rule: VariantRule,
    pub when_expr: Option<Expr>,
}

impl CompiledVariant {
    pub fn matches(&self, facts: VariantFacts, ctx: &EvalContext<'_>) -> bool {
        let r = &self.rule;
        r.focused.is_none_or(|v| v == facts.focused)
            && r.hovered.is_none_or(|v| v == facts.hovered)
            && r.selected.is_none_or(|v| v == facts.selected)
            && r.running.is_none_or(|v| v == facts.running)
            && r.installed.is_none_or(|v| v == facts.installed)
            && r.from_rem.is_none_or(|n| facts.usable_rem >= f32::from(n))
            && r.below_rem.is_none_or(|n| facts.usable_rem < f32::from(n))
            && r.aspect_min.is_none_or(|a| facts.aspect >= a)
            && r.input_mode.is_none_or(|m| facts.input_mode == Some(m))
            && self.when_expr.as_ref().is_none_or(|e| e.eval_bool(ctx))
    }
}

/// Freeform node kinds supported by `composition.version: 2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindV2 {
    Row,
    Column,
    Grid,
    Stack,
    Drawer,
    VirtualGrid,
    VirtualList,
    VirtualRail,
    VirtualOrbit,
    ExtensionSlot,
    Artwork,
    Logo,
    Title,
    Metadata,
    Actions,
    Progress,
    Button,
    Spacer,
    Clock,
    SearchTrigger,
    AllGamesTrigger,
}

impl KindV2 {
    pub const fn is_container(self) -> bool {
        matches!(
            self,
            Self::Row | Self::Column | Self::Grid | Self::Stack | Self::Drawer
        )
    }

    pub const fn is_focusable(self) -> bool {
        matches!(
            self,
            Self::VirtualGrid
                | Self::VirtualList
                | Self::VirtualRail
                | Self::VirtualOrbit
                | Self::Actions
                | Self::Button
                | Self::ExtensionSlot
                | Self::SearchTrigger
                | Self::AllGamesTrigger
        )
    }
}

/// Declarative v2 scene node mapped directly to Taffy/GPUI at runtime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeV2 {
    pub id: String,
    pub kind: KindV2,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NodeV2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<NodeV2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<GridTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GridTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<Inset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_blur_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vignette: Option<GradientMask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer_events: Option<PointerEvents>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height_rem: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grow: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<CollectionQuery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbit: Option<OrbitConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_slot: Option<ExtensionSlotSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_press: Option<StateAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<VariantRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_neighbors: Option<FocusNeighbors>,
}

/// Top-level `composition.version: 2` document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionV2 {
    pub version: u8,
    pub root: NodeV2,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, StateDecl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawer: Option<DrawerSpec>,
}

/// Immutable validated + pre-compiled v2 scene ready for zero-parse GPUI rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedV2 {
    pub root: CompiledNodeV2,
    pub state: BTreeMap<String, StateDecl>,
    pub drawer: Option<DrawerSpec>,
    pub node_count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledNodeV2 {
    pub node: NodeV2,
    pub when_expr: Option<Expr>,
    pub variants: Vec<CompiledVariant>,
    pub children: Vec<CompiledNodeV2>,
}
