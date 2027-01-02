//! Validated semantic node enum for unified declarative extension surfaces.

use serde::{Deserialize, Serialize};

use super::{
    BackgroundImage, ButtonVariant, ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair,
    LayoutStyle, ListItem, SegmentVariant, SelectOption, SurfaceGap, SurfaceSize, SurfaceTone,
    TabItem, TableColumn, TableRow, VideoFit, de_opt_bg,
};

fn d_one() -> f32 {
    1.0
}

/// Validated semantic node in a unified declarative surface.
/// Every `id` is namespaced as `ext:<ext_id>:<surface>:<node>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceNode {
    Layout {
        #[serde(default)]
        id: String,
        #[serde(flatten)]
        style: LayoutStyle,
        #[serde(default, deserialize_with = "de_opt_bg")]
        background_image: Option<BackgroundImage>,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Disclosure {
        #[serde(default)]
        id: String,
        title: String,
        #[serde(default)]
        open: bool,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Stack {
        #[serde(default)]
        id: String,
        #[serde(default)]
        gap: SurfaceGap,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Row {
        #[serde(default)]
        id: String,
        #[serde(default)]
        gap: SurfaceGap,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Section {
        #[serde(default)]
        id: String,
        title: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        children: Vec<SurfaceNode>,
    },
    Card {
        #[serde(default)]
        id: String,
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
        id: String,
        #[serde(default)]
        active: Option<String>,
        tabs: Vec<TabItem>,
    },
    Divider {
        #[serde(default)]
        id: String,
    },
    Spacer {
        #[serde(default)]
        id: String,
        #[serde(default)]
        size: SurfaceSize,
    },
    Text {
        #[serde(default)]
        id: String,
        text: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        size: SurfaceSize,
        #[serde(default)]
        bold: bool,
    },
    Rich {
        #[serde(default)]
        id: String,
        markdown: String,
    },
    Image {
        #[serde(default)]
        id: String,
        src: String,
        #[serde(default)]
        alt: Option<String>,
        #[serde(default)]
        size: SurfaceSize,
    },
    Video {
        #[serde(default)]
        id: String,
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
        #[serde(default)]
        id: String,
        name: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        size: SurfaceSize,
    },
    Badge {
        #[serde(default)]
        id: String,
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
        #[serde(default)]
        id: String,
        items: Vec<KvPair>,
    },
    Stat {
        #[serde(default)]
        id: String,
        label: String,
        value: String,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        tone: SurfaceTone,
    },
    Banner {
        #[serde(default)]
        id: String,
        #[serde(default)]
        title: Option<String>,
        text: String,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(default)]
        icon: Option<String>,
    },
    Empty {
        #[serde(default)]
        id: String,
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
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: Option<f64>,
        #[serde(default)]
        indeterminate: bool,
    },
    List {
        #[serde(default)]
        id: String,
        items: Vec<ListItem>,
    },
    Table {
        #[serde(default)]
        id: String,
        columns: Vec<TableColumn>,
        rows: Vec<TableRow>,
    },
    GameGrid {
        #[serde(default)]
        id: String,
        game_keys: Vec<String>,
        #[serde(default)]
        on_select: Option<String>,
    },
    ExternalGrid {
        #[serde(default)]
        id: String,
        items: Vec<ExternalGridItem>,
        #[serde(default)]
        on_select: Option<String>,
    },
    Chart {
        #[serde(default)]
        id: String,
        #[serde(default)]
        kind: ChartKind,
        #[serde(default)]
        title: Option<String>,
        series: Vec<ChartSeries>,
    },
    Diff {
        #[serde(default)]
        id: String,
        items: Vec<DiffItem>,
    },
    TextInput {
        #[serde(default)]
        id: String,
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
        #[serde(default)]
        id: String,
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
        #[serde(default)]
        id: String,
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
    Switch {
        #[serde(default)]
        id: String,
        name: String,
        label: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    Select {
        #[serde(default)]
        id: String,
        name: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: Option<String>,
        options: Vec<SelectOption>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    Segmented {
        #[serde(default)]
        id: String,
        #[serde(default)]
        variant: SegmentVariant,
        name: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: Option<String>,
        options: Vec<SelectOption>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    Checkbox {
        #[serde(default)]
        id: String,
        name: String,
        label: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        on_change: Option<String>,
    },
    FolderPicker {
        #[serde(default)]
        id: String,
        name: String,
        #[serde(default)]
        label: Option<String>,
        pick_id: String,
        #[serde(default)]
        handle_id: Option<String>,
        #[serde(default)]
        display: Option<String>,
        #[serde(default)]
        on_pick: Option<String>,
    },
    FilePicker {
        #[serde(default)]
        id: String,
        name: String,
        #[serde(default)]
        label: Option<String>,
        pick_id: String,
        #[serde(default)]
        handle_id: Option<String>,
        #[serde(default)]
        display: Option<String>,
        #[serde(default)]
        filters: Vec<String>,
        #[serde(default)]
        on_pick: Option<String>,
    },
    Button {
        #[serde(default)]
        id: String,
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
        #[serde(default)]
        id: String,
        label: String,
        url: String,
        #[serde(default)]
        icon: Option<String>,
    },
    Unsupported {
        #[serde(default)]
        id: String,
        raw_type: String,
    },
}

impl SurfaceNode {
    pub(super) fn id_mut(&mut self) -> &mut String {
        match self {
            Self::Layout { id, .. }
            | Self::Disclosure { id, .. }
            | Self::Stack { id, .. }
            | Self::Row { id, .. }
            | Self::Section { id, .. }
            | Self::Card { id, .. }
            | Self::Tabs { id, .. }
            | Self::Divider { id }
            | Self::Spacer { id, .. }
            | Self::Text { id, .. }
            | Self::Rich { id, .. }
            | Self::Image { id, .. }
            | Self::Video { id, .. }
            | Self::Icon { id, .. }
            | Self::Badge { id, .. }
            | Self::Kv { id, .. }
            | Self::Stat { id, .. }
            | Self::Banner { id, .. }
            | Self::Empty { id, .. }
            | Self::Progress { id, .. }
            | Self::List { id, .. }
            | Self::Table { id, .. }
            | Self::GameGrid { id, .. }
            | Self::ExternalGrid { id, .. }
            | Self::Chart { id, .. }
            | Self::Diff { id, .. }
            | Self::TextInput { id, .. }
            | Self::Search { id, .. }
            | Self::Number { id, .. }
            | Self::Switch { id, .. }
            | Self::Select { id, .. }
            | Self::Segmented { id, .. }
            | Self::Checkbox { id, .. }
            | Self::FolderPicker { id, .. }
            | Self::FilePicker { id, .. }
            | Self::Button { id, .. }
            | Self::Link { id, .. }
            | Self::Unsupported { id, .. } => id,
        }
    }
}
