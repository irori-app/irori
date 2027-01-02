//! Validated semantic node AST for unified declarative extension surfaces.

use serde::{Deserialize, Serialize};

use super::{
    BackgroundImage, ButtonVariant, ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair,
    LayoutStyle, ListItem, SegmentVariant, SelectOption, SurfaceGap, SurfaceSize, SurfaceTone,
    TabItem, TableColumn, TableRow, VideoFit, de_opt_bg,
};

camel_struct! {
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

/// Validated semantic node in a unified declarative surface.
/// Every `id` is namespaced as `ext:<ext_id>:<surface>:<node>`.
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
