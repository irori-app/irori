//! Validated semantic node AST for unified declarative extension surfaces.

use serde::{Deserialize, Serialize};

use super::{
    BackgroundImage, ButtonVariant, ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair,
    LayoutStyle, ListItem, SegmentVariant, SelectOption, SurfaceGap, SurfaceSize, SurfaceTone,
    TabItem, TableColumn, TableRow, VideoFit, de_opt_bg,
};

fn d_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToggleNode {
    pub name: String,
    pub label: String,
    pub checked: bool,
    pub disabled: bool,
    pub on_change: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChoiceNode {
    pub variant: SegmentVariant,
    pub name: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub options: Vec<SelectOption>,
    pub disabled: bool,
    pub on_change: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PickerNode {
    pub name: String,
    pub label: Option<String>,
    pub pick_id: String,
    pub handle_id: Option<String>,
    pub display: Option<String>,
    pub filters: Vec<String>,
    pub on_pick: Option<String>,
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
    Disclosure {
        title: String,
        #[serde(default)]
        open: bool,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Stack {
        #[serde(default)]
        gap: SurfaceGap,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Row {
        #[serde(default)]
        gap: SurfaceGap,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Section {
        title: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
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
    Text {
        text: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        size: SurfaceSize,
        #[serde(default)]
        bold: bool,
    },
    Rich {
        markdown: String,
    },
    Image {
        src: String,
        #[serde(default)]
        alt: Option<String>,
        #[serde(default)]
        size: SurfaceSize,
    },
    Video {
        src: String,
        #[serde(default)]
        size: SurfaceSize,
        #[serde(default)]
        autoplay: bool,
        #[serde(default, alias = "loop")]
        looped: bool,
        #[serde(default)]
        muted: bool,
        #[serde(default = "d_one")]
        volume: f32,
        #[serde(default)]
        fit: VideoFit,
        #[serde(default)]
        on_end: Option<String>,
    },
    Icon {
        name: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        size: SurfaceSize,
    },
    Badge {
        #[serde(default)]
        size: SurfaceSize,
        #[serde(default)]
        preview_for: Option<String>,
        text: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        icon: Option<String>,
    },
    Kv {
        items: Vec<KvPair>,
    },
    Stat {
        label: String,
        value: String,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        tone: SurfaceTone,
    },
    Banner {
        #[serde(default)]
        title: Option<String>,
        text: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        icon: Option<String>,
    },
    Empty {
        title: String,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        action_label: Option<String>,
        #[serde(default)]
        action: Option<String>,
    },
    Progress {
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: Option<f64>,
        #[serde(default)]
        indeterminate: bool,
    },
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
    TextInput {
        name: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    Search {
        name: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        on_change: Option<String>,
        #[serde(default)]
        on_submit: Option<String>,
    },
    Number {
        name: String,
        #[serde(default)]
        label: Option<String>,
        value: f64,
        #[serde(default)]
        min: Option<f64>,
        #[serde(default)]
        max: Option<f64>,
        #[serde(default)]
        step: Option<f64>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    Switch(ToggleNode),
    Select(ChoiceNode),
    Segmented(ChoiceNode),
    Checkbox(ToggleNode),
    FolderPicker(PickerNode),
    FilePicker(PickerNode),
    Button {
        label: String,
        #[serde(default)]
        variant: ButtonVariant,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        disabled: bool,
        action: String,
        #[serde(default)]
        confirm: Option<String>,
    },
    Link {
        label: String,
        url: String,
        #[serde(default)]
        icon: Option<String>,
    },
    Unsupported {
        raw_type: String,
    },
}
