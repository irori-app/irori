//! Unified 6-surface declarative UI AST (`page`, `widget`, `dialog`, `wizard`,
//! `sheet`, `overlay`) and 14 host-executed declarative effects.

#[path = "surface_effects.rs"]
mod effects;
#[path = "surface_nodes.rs"]
mod nodes;
#[path = "surface_validate.rs"]
mod validate;

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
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

pub const SURFACE_VERSION: u32 = 1;
pub const MAX_SURFACE_DEPTH: usize = 24;
pub const MAX_SURFACE_NODES: usize = 4_000;
pub const MAX_SURFACE_STATE_BYTES: usize = 256 * 1024;
pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_SURFACE_TEXT_CHARS: usize = 4_000;
pub const MAX_RICH_CHARS: usize = 32_768;
pub const MAX_WIZARD_STEPS: usize = 16;
pub const MAX_WIDGET_ACTIONS: usize = 3;

const ALLOWED_ICONS: &str = "activity alert alert-circle alert-triangle archive arrow-down \
arrow-left arrow-right arrow-up award bell bookmark box brand-epic-games brand-gog brand-igdb \
brand-metacritic brand-steam calendar cast check check-circle chevron-down chevron-left \
chevron-right chevron-up clock cloud code cog compass copy database download edit external-link \
eye file filter flag folder folder-open folder-plus gamepad globe grid hard-drive heart help \
home image inbox info key layers library link list lock log-in log-out menu minus monitor news \
package palette pause pin play plus puzzle refresh rss save search server settings share shield \
sliders sparkle star stop sync tag terminal trash trophy undo unlock upload user wifi wrench x";

/// Returns `true` when `name` is in the allowlisted declarative surface icon set.
pub fn is_allowed_surface_icon(name: &str) -> bool {
    ALLOWED_ICONS.split_ascii_whitespace().any(|k| k == name)
}

/// Feature capability descriptor returned in `irori ext capabilities` and `app.capabilities`.
pub fn surface_capabilities() -> Value {
    json!({
        "surfaces": ["dialog", "wizard", "page", "sheet", "widget", "overlay"],
        "nodes": [
            "layout", "disclosure", "stack", "row", "section", "card", "tabs", "divider", "spacer",
            "text", "rich", "image", "video", "icon", "badge", "kv", "stat", "banner", "empty",
            "progress", "list", "table", "gameGrid", "externalGrid", "chart", "diff", "textInput",
            "search", "number", "switch", "select", "segmented", "checkbox", "folderPicker",
            "filePicker", "button", "link"
        ],
        "effects": [
            "http", "pickFolder", "pickFile", "schedule", "startJob", "toast", "close", "navigate",
            "openMetadataEditor", "openCovers", "openGameSettings", "openSurface", "authWebSignIn",
            "moveDir"
        ],
        "features": [
            "layout", "disclosure", "page.maxWidth", "card.backgroundImage",
            "layout.backgroundImage", "image.game-hero", "chart.sparkline", "widget.bp_overlay"
        ],
        "limits": {
            "depth": MAX_SURFACE_DEPTH, "nodes": MAX_SURFACE_NODES,
            "stateBytes": MAX_SURFACE_STATE_BYTES, "wizardSteps": MAX_WIZARD_STEPS,
            "widgetActions": MAX_WIDGET_ACTIONS, "effects": MAX_EFFECTS,
            "titleChars": MAX_TITLE_CHARS, "textChars": MAX_SURFACE_TEXT_CHARS,
            "richChars": MAX_RICH_CHARS
        }
    })
}

macro_rules! surface_enum {
    ($name:ident, default $def:ident, $($v:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $def, $($v),+ }
    };
}

surface_enum!(SurfaceTone, default Neutral, Accent, Success, Warning, Danger, Muted);
surface_enum!(SurfaceSize, default Md, Sm, Lg);
surface_enum!(SurfaceGap, default Normal, Tight, Loose);
surface_enum!(DialogWidth, default Normal, Narrow, Wide);
surface_enum!(ButtonVariant, default Secondary, Primary, Outline, Danger, Ghost);
surface_enum!(ChartKind, default Bar, Line, Donut, Sparkline);
surface_enum!(SegmentVariant, default Default, Compact, Scale);
surface_enum!(VideoFit, default Contain, Cover);
surface_enum!(LayoutDirection, default Column, Row);
surface_enum!(LayoutAlign, default Stretch, Start, Center, End);
surface_enum!(LayoutJustify, default Start, Center, End, Between);
surface_enum!(LayoutBackground, default None, Panel, Card, Accent);
surface_enum!(BackgroundFit, default Cover, Contain, Fill);

impl SurfaceGap {
    pub const fn pixels(self) -> u16 {
        match self {
            Self::Tight => 6,
            Self::Normal => 12,
            Self::Loose => 20,
        }
    }
}

fn d_opacity() -> f32 {
    0.25
}
fn d_half() -> f32 {
    0.5
}
fn d_true() -> bool {
    true
}
fn d_gap() -> u16 {
    SurfaceGap::Normal.pixels()
}

pub(super) fn de_opt_bg<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<BackgroundImage>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawBg {
        Str(String),
        Obj(BackgroundImage),
    }
    Ok(match Option::<RawBg>::deserialize(d)? {
        None => None,
        Some(RawBg::Str(src)) => Some(BackgroundImage {
            src,
            fit: BackgroundFit::Cover,
            opacity: d_opacity(),
            position_x: d_half(),
            position_y: d_half(),
        }),
        Some(RawBg::Obj(bg)) => Some(bg),
    })
}

fn de_gap<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawGap {
        Num(u16),
        Named(SurfaceGap),
    }
    Ok(match RawGap::deserialize(d)? {
        RawGap::Num(n) => n,
        RawGap::Named(g) => g.pixels(),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundImage {
    pub src: String,
    #[serde(default)]
    pub fit: BackgroundFit,
    #[serde(default = "d_opacity")]
    pub opacity: f32,
    #[serde(default = "d_half")]
    pub position_x: f32,
    #[serde(default = "d_half")]
    pub position_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutStyle {
    #[serde(default)]
    pub direction: LayoutDirection,
    #[serde(default)]
    pub align: LayoutAlign,
    #[serde(default)]
    pub justify: LayoutJustify,
    #[serde(default)]
    pub wrap: bool,
    #[serde(default)]
    pub min_item_width: Option<u16>,
    #[serde(default = "d_gap", deserialize_with = "de_gap")]
    pub gap: u16,
    #[serde(default)]
    pub padding: u16,
    #[serde(default)]
    pub max_width: Option<u16>,
    #[serde(default)]
    pub min_height: Option<u16>,
    #[serde(default)]
    pub grow: u16,
    #[serde(default)]
    pub basis: Option<u16>,
    #[serde(default)]
    pub background: LayoutBackground,
    #[serde(default)]
    pub border: bool,
    #[serde(default)]
    pub radius: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ExtSurface {
    Overlay {
        #[serde(default)]
        body: Vec<SurfaceNode>,
        #[serde(default = "d_true")]
        dismissible: bool,
        #[serde(default)]
        on_dismiss: Option<String>,
    },
    Dialog {
        title: String,
        #[serde(default)]
        width: DialogWidth,
        #[serde(default)]
        body: Vec<SurfaceNode>,
        #[serde(default)]
        footer: Vec<SurfaceNode>,
    },
    Wizard {
        title: String,
        steps: Vec<WizardStep>,
        #[serde(default)]
        current_step: usize,
    },
    Page {
        title: String,
        #[serde(default)]
        max_width: Option<u16>,
        #[serde(default)]
        body: Vec<SurfaceNode>,
    },
    Sheet {
        title: String,
        #[serde(default)]
        body: Vec<SurfaceNode>,
    },
    Widget {
        #[serde(default)]
        body: Vec<SurfaceNode>,
        #[serde(default)]
        actions: Vec<SurfaceNode>,
    },
}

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceTurnPayload {
    pub surface: String,
    pub phase: String,
    #[serde(default)]
    pub props: Value,
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub msg: Option<Value>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub body: Vec<SurfaceNode>,
    #[serde(default)]
    pub footer: Vec<SurfaceNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabItem {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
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
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub tone: SurfaceTone,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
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
    #[serde(default)]
    pub cells: Vec<String>,
    #[serde(default)]
    pub action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalGridItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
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
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub tone: SurfaceTone,
}

const KNOWN_NODE_TYPES: &str = "layout disclosure stack row section card tabs divider spacer text \
rich image video icon badge kv stat banner empty progress list table gameGrid externalGrid chart \
diff textInput search number switch select segmented checkbox folderPicker filePicker button link \
unsupported";

fn snake_to_camel(k: &str) -> String {
    let mut out = String::with_capacity(k.len());
    let mut up = false;
    for ch in k.chars() {
        if ch == '_' {
            up = true;
        } else if up {
            out.extend(ch.to_uppercase());
            up = false;
        } else {
            out.push(ch);
        }
    }
    out
}

pub(super) fn normalize_json(v: &mut Value, depth: usize) {
    if depth > MAX_SURFACE_DEPTH + 4 {
        return;
    }
    match v {
        Value::Array(arr) => arr.iter_mut().for_each(|x| normalize_json(x, depth + 1)),
        Value::Object(map) => {
            let renames: Vec<(String, String)> = map
                .keys()
                .filter(|k| k.contains('_'))
                .map(|k| (k.clone(), snake_to_camel(k)))
                .collect();
            for (old, new) in renames {
                if !map.contains_key(&new)
                    && let Some(val) = map.remove(&old)
                {
                    map.insert(new, val);
                }
            }
            if let Some(ty) = map.get("type").and_then(Value::as_str).map(str::to_owned) {
                let mapped = if ty.contains('_') {
                    snake_to_camel(&ty)
                } else {
                    ty.clone()
                };
                if KNOWN_NODE_TYPES
                    .split_ascii_whitespace()
                    .any(|k| k == mapped)
                {
                    if mapped != ty {
                        map.insert("type".into(), Value::String(mapped.clone()));
                    }
                    if mapped == "layout"
                        && !map.contains_key("wrap")
                        && map.contains_key("minItemWidth")
                    {
                        map.insert("wrap".into(), Value::Bool(true));
                    }
                } else {
                    let id = map.get("id").cloned();
                    map.clear();
                    map.insert("type".into(), Value::String("unsupported".into()));
                    map.insert("rawType".into(), Value::String(ty));
                    if let Some(id) = id {
                        map.insert("id".into(), id);
                    }
                    return;
                }
            }
            for child in map.values_mut() {
                normalize_json(child, depth + 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
