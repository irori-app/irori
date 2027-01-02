//! Unified 6-surface declarative UI AST (`page`, `widget`, `dialog`, `wizard`,
//! `sheet`, `overlay`) and 14 host-executed declarative effects.
//!
//! Preserves 100% compatibility with v1 [`super::UiSlotNode`] while providing
//! full parity with Heronite HUI plus Irori-specific extensions (`sparkline`,
//! `bp_overlay` Quick Access widgets, and `outline` button emphasis).

#[path = "surface_effects.rs"]
mod effects;
#[path = "surface_nodes.rs"]
mod nodes;
#[path = "surface_validate.rs"]
mod validate;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use self::effects::{
    MAX_EFFECT_ARGS_BYTES, MAX_EFFECT_BODY_BYTES, MAX_EFFECT_HEADERS, MAX_EFFECTS, MAX_JOBS,
    MAX_MOVES, MAX_ROUTE_CHARS, MAX_SCHEDULE_MS, MAX_SCHEDULES, MAX_TOAST_CHARS, MIN_SCHEDULE_MS,
    SurfaceEffect, validate_effects,
};
pub use self::nodes::SurfaceNode;
pub use self::validate::{
    has_forbidden_format_char, is_valid_image_src, is_valid_video_src, parse_surface,
    parse_surface_frame, sanitize_clean_text, validate_state_size,
};

/// Current declarative surface protocol version.
pub const SURFACE_VERSION: u32 = 1;
/// Maximum nesting depth of a declarative surface tree.
pub const MAX_SURFACE_DEPTH: usize = 24;
/// Maximum total nodes across a single declarative surface.
pub const MAX_SURFACE_NODES: usize = 4_000;
/// Maximum serialized byte size of a surface's `state` payload (256 KiB).
pub const MAX_SURFACE_STATE_BYTES: usize = 256 * 1024;
/// Maximum characters in titles, labels, and headings.
pub const MAX_TITLE_CHARS: usize = 120;
/// Maximum characters in body text fields.
pub const MAX_SURFACE_TEXT_CHARS: usize = 4_000;
/// Maximum characters in `Rich` Markdown blocks.
pub const MAX_RICH_CHARS: usize = 32_768;
/// Maximum wizard steps in a `Wizard` surface.
pub const MAX_WIZARD_STEPS: usize = 16;
/// Maximum header action icon buttons in a `Widget` surface.
pub const MAX_WIDGET_ACTIONS: usize = 3;

/// Complete list of safe declarative icon identifiers.
pub const ALLOWED_SURFACE_ICONS: &[&str] = &[
    "activity",
    "alert",
    "alert-circle",
    "alert-triangle",
    "archive",
    "arrow-down",
    "arrow-left",
    "arrow-right",
    "arrow-up",
    "award",
    "bell",
    "bookmark",
    "box",
    "brand-epic-games",
    "brand-gog",
    "brand-igdb",
    "brand-metacritic",
    "brand-steam",
    "calendar",
    "cast",
    "check",
    "check-circle",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "clock",
    "cloud",
    "code",
    "cog",
    "compass",
    "copy",
    "database",
    "download",
    "edit",
    "external-link",
    "eye",
    "file",
    "filter",
    "flag",
    "folder",
    "folder-open",
    "folder-plus",
    "gamepad",
    "globe",
    "grid",
    "hard-drive",
    "heart",
    "help",
    "home",
    "image",
    "inbox",
    "info",
    "key",
    "layers",
    "library",
    "link",
    "list",
    "lock",
    "log-in",
    "log-out",
    "menu",
    "minus",
    "monitor",
    "news",
    "package",
    "palette",
    "pause",
    "pin",
    "play",
    "plus",
    "puzzle",
    "refresh",
    "rss",
    "save",
    "search",
    "server",
    "settings",
    "share",
    "shield",
    "sliders",
    "sparkle",
    "star",
    "stop",
    "sync",
    "tag",
    "terminal",
    "trash",
    "trophy",
    "undo",
    "unlock",
    "upload",
    "user",
    "wifi",
    "wrench",
    "x",
];

/// Feature capability descriptor returned in `irori ext capabilities` and `app.capabilities`.
pub fn surface_capabilities() -> Value {
    json!({
        "surfaces": ["dialog", "wizard", "page", "sheet", "widget", "overlay"],
        "nodes": [
            "layout", "disclosure", "stack", "row", "section", "card", "tabs", "divider", "spacer",
            "text", "rich", "image", "video", "icon", "badge", "kv", "stat", "banner", "empty", "progress",
            "list", "table", "gameGrid", "externalGrid", "chart", "diff",
            "textInput", "search", "number", "switch", "select", "segmented", "checkbox",
            "folderPicker", "filePicker", "button", "link"
        ],
        "effects": [
            "http", "pickFolder", "pickFile", "schedule", "startJob", "toast", "close", "navigate",
            "openMetadataEditor", "openCovers", "openGameSettings", "openSurface", "authWebSignIn", "moveDir"
        ],
        "features": [
            "layout", "disclosure", "page.maxWidth", "card.backgroundImage",
            "layout.backgroundImage", "image.game-hero", "chart.sparkline", "widget.bp_overlay"
        ],
        "limits": {
            "depth": MAX_SURFACE_DEPTH,
            "nodes": MAX_SURFACE_NODES,
            "stateBytes": MAX_SURFACE_STATE_BYTES,
            "wizardSteps": MAX_WIZARD_STEPS,
            "widgetActions": MAX_WIDGET_ACTIONS,
            "effects": MAX_EFFECTS,
            "titleChars": MAX_TITLE_CHARS,
            "textChars": MAX_SURFACE_TEXT_CHARS,
            "richChars": MAX_RICH_CHARS
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Muted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceSize {
    Sm,
    #[default]
    Md,
    Lg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceGap {
    Tight,
    #[default]
    Normal,
    Loose,
}

impl SurfaceGap {
    pub const fn pixels(self) -> u16 {
        match self {
            Self::Tight => 6,
            Self::Normal => 12,
            Self::Loose => 20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DialogWidth {
    Narrow,
    #[default]
    Normal,
    Wide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Outline,
    Danger,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Donut,
    Sparkline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SegmentVariant {
    #[default]
    Default,
    Compact,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoFit {
    #[default]
    Contain,
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutDirection {
    #[default]
    Column,
    Row,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutAlign {
    Start,
    Center,
    End,
    #[default]
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutJustify {
    #[default]
    Start,
    Center,
    End,
    Between,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutBackground {
    #[default]
    None,
    Panel,
    Card,
    Accent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundFit {
    #[default]
    Cover,
    Contain,
    Fill,
}

/// Decorative background image on a `layout` or `card` container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundImage {
    pub src: String,
    pub fit: BackgroundFit,
    pub opacity: f32,
    pub position_x: f32,
    pub position_y: f32,
}

/// Responsive layout properties for [`SurfaceNode::Layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutStyle {
    pub direction: LayoutDirection,
    pub align: LayoutAlign,
    pub justify: LayoutJustify,
    pub wrap: bool,
    pub min_item_width: Option<u16>,
    pub gap: u16,
    pub padding: u16,
    pub max_width: Option<u16>,
    pub min_height: Option<u16>,
    pub grow: u16,
    pub basis: Option<u16>,
    pub background: LayoutBackground,
    pub border: bool,
    pub radius: Option<u16>,
}

/// Top-level unified declarative surface (`dialog`, `wizard`, `page`, `sheet`, `widget`, `overlay`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ExtSurface {
    Overlay {
        body: Vec<SurfaceNode>,
        dismissible: bool,
        #[serde(default, rename = "onDismiss", skip_serializing_if = "Option::is_none")]
        on_dismiss: Option<String>,
    },
    Dialog {
        title: String,
        #[serde(default)]
        width: DialogWidth,
        body: Vec<SurfaceNode>,
        #[serde(default)]
        footer: Vec<SurfaceNode>,
    },
    Wizard {
        title: String,
        steps: Vec<WizardStep>,
        #[serde(default, rename = "currentStep")]
        current_step: usize,
    },
    Page {
        title: String,
        #[serde(default, rename = "maxWidth", skip_serializing_if = "Option::is_none")]
        max_width: Option<u16>,
        body: Vec<SurfaceNode>,
    },
    Sheet {
        title: String,
        body: Vec<SurfaceNode>,
    },
    Widget {
        body: Vec<SurfaceNode>,
        #[serde(default)]
        actions: Vec<SurfaceNode>,
    },
}

/// Complete response returned by a `ui.surface` (`open` / `update`) turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceFrame {
    pub version: u32,
    pub surface: ExtSurface,
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub effects: Vec<SurfaceEffect>,
}

/// Turn payload delivered to an extension's `ui.surface` hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceTurnPayload {
    pub surface: String,
    pub phase: String,
    #[serde(default)]
    pub props: Value,
    #[serde(default)]
    pub state: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardStep {
    pub id: String,
    pub title: String,
    pub body: Vec<SurfaceNode>,
    #[serde(default)]
    pub footer: Vec<SurfaceNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabItem {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub body: Vec<SurfaceNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvPair {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub tone: SurfaceTone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListItem {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default)]
    pub tone: SurfaceTone,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableColumn {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    pub id: String,
    pub cells: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalGridItem {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSeries {
    pub label: String,
    pub points: Vec<(String, f64)>,
    #[serde(default)]
    pub tone: SurfaceTone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffItem {
    pub label: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectOption {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub tone: SurfaceTone,
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
