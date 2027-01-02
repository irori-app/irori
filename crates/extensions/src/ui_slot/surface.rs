//! Unified 6-surface declarative UI AST (`page`, `widget`, `dialog`, `wizard`,
//! `sheet`, `overlay`) and 14 host-executed declarative effects.

macro_rules! camel_struct {
    ($($name:ident { $($f:ident : $t:ty),+ $(,)? })+) => {$(
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $(pub $f: $t),+ }
    )+};
}

macro_rules! surface_enum {
    ($($name:ident: $def:ident $(, $v:ident)+);+ $(;)?) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $def, $($v),+ }
    )+};
}

#[path = "surface_effects.rs"]
mod effects;
#[path = "surface_validate.rs"]
mod validate;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

pub(crate) use self::effects::validate_effects;
pub use self::effects::{
    MAX_EFFECT_ARGS_BYTES, MAX_EFFECT_BODY_BYTES, MAX_EFFECT_HEADERS, MAX_EFFECTS, MAX_JOBS,
    MAX_MOVES, MAX_ROUTE_CHARS, MAX_SCHEDULE_MS, MAX_SCHEDULES, MAX_TOAST_CHARS, MIN_SCHEDULE_MS,
    SurfaceEffect,
};
pub(crate) use self::validate::{bad_char, check_filters, id_ok};
pub use self::validate::{parse_surface_frame, sanitize_clean_text};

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

const KNOWN_NODE_TYPES: &str = "layout disclosure stack row section card tabs divider spacer text \
rich image video icon badge kv stat banner empty progress list table gameGrid externalGrid chart \
diff textInput search number switch select segmented checkbox folderPicker filePicker button link \
unsupported";

pub(crate) fn is_allowed_surface_icon(name: &str) -> bool {
    ALLOWED_ICONS.split(' ').any(|k| k == name)
}

pub(crate) fn surface_capabilities() -> Value {
    json!({
        "surfaces": ["dialog", "wizard", "page", "sheet", "widget", "overlay"],
        "nodes": KNOWN_NODE_TYPES.split(' ').filter(|k| *k != "unsupported").collect::<Vec<_>>(),
        "effects": ["http", "pickFolder", "pickFile", "schedule", "startJob", "toast", "close", "navigate", "openMetadataEditor", "openCovers", "openGameSettings", "openSurface", "authWebSignIn", "moveDir"],
        "features": ["layout", "disclosure", "page.maxWidth", "card.backgroundImage", "layout.backgroundImage", "image.game-hero", "chart.sparkline", "widget.bp_overlay"],
        "limits": { "depth": MAX_SURFACE_DEPTH, "nodes": MAX_SURFACE_NODES, "stateBytes": MAX_SURFACE_STATE_BYTES, "wizardSteps": MAX_WIZARD_STEPS, "widgetActions": MAX_WIDGET_ACTIONS, "effects": MAX_EFFECTS, "titleChars": MAX_TITLE_CHARS, "textChars": MAX_SURFACE_TEXT_CHARS, "richChars": MAX_RICH_CHARS }
    })
}

surface_enum!(
    SurfaceTone: Neutral, Accent, Success, Warning, Danger, Muted;
    SurfaceSize: Md, Sm, Lg;
    SurfaceGap: Normal, Tight, Loose;
    DialogWidth: Normal, Narrow, Wide;
    ButtonVariant: Secondary, Primary, Outline, Danger, Ghost;
    ChartKind: Bar, Line, Donut, Sparkline;
    SegmentVariant: Default, Compact, Scale;
    VideoFit: Contain, Cover;
    LayoutDirection: Column, Row;
    LayoutAlign: Stretch, Start, Center, End;
    LayoutJustify: Start, Center, End, Between;
    LayoutBackground: None, Panel, Card, Accent;
    BackgroundFit: Cover, Contain, Fill;
);

impl SurfaceGap {
    pub const fn pixels(self) -> u16 {
        match self {
            Self::Tight => 6,
            Self::Normal => 12,
            Self::Loose => 20,
        }
    }
}

fn d_true() -> bool {
    true
}
fn d_half() -> f32 {
    0.5
}
fn d_op() -> f32 {
    0.25
}
fn d_one() -> f32 {
    1.0
}
fn d_gap() -> u16 {
    12
}

fn de_opt_bg<'de, D: Deserializer<'de>>(d: D) -> Result<Option<BackgroundImage>, D::Error> {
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
            ..Default::default()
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
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundImage {
    pub src: String,
    pub fit: BackgroundFit,
    #[serde(default = "d_op")]
    pub opacity: f32,
    #[serde(default = "d_half")]
    pub position_x: f32,
    #[serde(default = "d_half")]
    pub position_y: f32,
}
impl Default for BackgroundImage {
    fn default() -> Self {
        Self {
            src: String::new(),
            fit: BackgroundFit::Cover,
            opacity: 0.25,
            position_x: 0.5,
            position_y: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LayoutStyle {
    pub direction: LayoutDirection,
    pub align: LayoutAlign,
    pub justify: LayoutJustify,
    pub wrap: bool,
    pub min_item_width: Option<u16>,
    #[serde(default = "d_gap", deserialize_with = "de_gap")]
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
impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            direction: LayoutDirection::Column,
            align: LayoutAlign::Stretch,
            justify: LayoutJustify::Start,
            wrap: false,
            min_item_width: None,
            gap: 12,
            padding: 0,
            max_width: None,
            min_height: None,
            grow: 0,
            basis: None,
            background: LayoutBackground::None,
            border: false,
            radius: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MediaNode {
    pub src: String,
    pub alt: Option<String>,
    pub size: SurfaceSize,
    pub autoplay: bool,
    #[serde(alias = "loop")]
    pub looped: bool,
    pub muted: bool,
    #[serde(default = "d_one")]
    pub volume: f32,
    pub fit: VideoFit,
    pub on_end: Option<String>,
}
impl Default for MediaNode {
    fn default() -> Self {
        Self {
            src: String::new(),
            alt: None,
            size: SurfaceSize::Md,
            autoplay: false,
            looped: false,
            muted: false,
            volume: 1.0,
            fit: VideoFit::Contain,
            on_end: None,
        }
    }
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
pub struct SurfaceNode {
    #[serde(default)]
    pub id: String,
    #[serde(flatten)]
    pub kind: SurfaceNodeKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceNodeKind {
    Layout {
        #[serde(flatten)]
        style: LayoutStyle,
        #[serde(default, deserialize_with = "de_opt_bg")]
        background_image: Option<BackgroundImage>,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Disclosure(DisclosureNode),
    Stack(BoxNode),
    Row(BoxNode),
    Section(SectionNode),
    Card {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default, deserialize_with = "de_opt_bg")]
        background_image: Option<BackgroundImage>,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Tabs {
        #[serde(default)]
        active: Option<String>,
        tabs: Vec<TabItem>,
    },
    Divider,
    Spacer {
        #[serde(default)]
        size: SurfaceSize,
    },
    Text(TextNode),
    Rich {
        markdown: String,
    },
    Image(MediaNode),
    Video(MediaNode),
    Icon(IconNode),
    Badge(BadgeNode),
    Kv {
        items: Vec<KvPair>,
    },
    Stat(StatNode),
    Banner(CalloutNode),
    Empty(CalloutNode),
    Progress(ProgressNode),
    List {
        items: Vec<ListItem>,
    },
    Table {
        columns: Vec<TableColumn>,
        rows: Vec<TableRow>,
    },
    GameGrid {
        game_keys: Vec<String>,
        #[serde(default)]
        on_select: Option<String>,
    },
    ExternalGrid {
        items: Vec<ExternalGridItem>,
        #[serde(default)]
        on_select: Option<String>,
    },
    Chart {
        #[serde(default)]
        kind: ChartKind,
        #[serde(default)]
        title: Option<String>,
        series: Vec<ChartSeries>,
    },
    Diff {
        items: Vec<DiffItem>,
    },
    TextInput(TextFieldNode),
    Search(TextFieldNode),
    Number(NumberNode),
    Switch(ToggleNode),
    Select(ChoiceNode),
    Segmented(ChoiceNode),
    Checkbox(ToggleNode),
    FolderPicker(PickerNode),
    FilePicker(PickerNode),
    Button(ButtonNode),
    Link(LinkNode),
    Unsupported {
        raw_type: String,
    },
}

camel_struct! {
    WizardStep { id: String, title: String, body: Vec<SurfaceNode>, footer: Vec<SurfaceNode> }
    TabItem { id: String, label: String, icon: Option<String>, body: Vec<SurfaceNode> }
    KvPair { label: String, value: String, tone: SurfaceTone }
    ListItem { id: String, title: String, subtitle: Option<String>, badge: Option<String>, tone: SurfaceTone, icon: Option<String>, action: Option<String> }
    TableColumn { key: String, label: String }
    TableRow { id: String, cells: Vec<String>, action: Option<String> }
    ExternalGridItem { id: String, title: String, subtitle: Option<String>, image: Option<String>, badge: Option<String> }
    ChartSeries { label: String, points: Vec<(String, f64)>, tone: SurfaceTone }
    DiffItem { label: String, before: String, after: String }
    SelectOption { value: String, label: String, icon: Option<String>, tone: SurfaceTone }
    BoxNode { gap: SurfaceGap, wrap: bool, children: Vec<SurfaceNode> }
    CalloutNode { title: Option<String>, text: String, detail: Option<String>, tone: SurfaceTone, icon: Option<String>, action_label: Option<String>, action: Option<String> }
    TextFieldNode { name: String, label: Option<String>, value: String, placeholder: Option<String>, disabled: bool, on_change: Option<String>, on_submit: Option<String> }
    ToggleNode { name: String, label: String, checked: bool, disabled: bool, on_change: Option<String> }
    ChoiceNode { variant: SegmentVariant, name: String, label: Option<String>, value: Option<String>, options: Vec<SelectOption>, disabled: bool, on_change: Option<String> }
    PickerNode { name: String, label: Option<String>, pick_id: String, handle_id: Option<String>, display: Option<String>, filters: Vec<String>, on_pick: Option<String> }
    DisclosureNode { title: String, open: bool, children: Vec<SurfaceNode> }
    SectionNode { title: String, description: Option<String>, children: Vec<SurfaceNode> }
    TextNode { text: String, tone: SurfaceTone, size: SurfaceSize, bold: bool }
    IconNode { name: String, tone: SurfaceTone, size: SurfaceSize }
    BadgeNode { size: SurfaceSize, preview_for: Option<String>, text: String, tone: SurfaceTone, icon: Option<String> }
    StatNode { label: String, value: String, detail: Option<String>, tone: SurfaceTone }
    ProgressNode { label: Option<String>, value: Option<f64>, indeterminate: bool }
    NumberNode { name: String, label: Option<String>, value: f64, min: Option<f64>, max: Option<f64>, step: Option<f64>, disabled: bool, on_change: Option<String> }
    ButtonNode { label: String, variant: ButtonVariant, icon: Option<String>, disabled: bool, action: String, confirm: Option<String> }
    LinkNode { label: String, url: String, icon: Option<String> }
}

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
            let renames: Vec<_> = map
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
                if KNOWN_NODE_TYPES.split(' ').any(|k| k == mapped) {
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
            map.values_mut().for_each(|c| normalize_json(c, depth + 1));
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
