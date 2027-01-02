//! Validated semantic node enum for unified declarative extension surfaces.

use serde::{Deserialize, Serialize};

use super::{
    BackgroundImage, ButtonVariant, ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair,
    LayoutStyle, ListItem, SegmentVariant, SelectOption, SurfaceGap, SurfaceSize, SurfaceTone,
    TabItem, TableColumn, TableRow, VideoFit,
};

/// Validated semantic node in a unified declarative surface.
/// Every `id` is namespaced as `ext:<ext_id>:<surface>:<node>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SurfaceNode {
    Layout {
        id: String,
        #[serde(flatten)]
        style: LayoutStyle,
        #[serde(
            default,
            rename = "backgroundImage",
            skip_serializing_if = "Option::is_none"
        )]
        background_image: Option<BackgroundImage>,
        children: Vec<SurfaceNode>,
    },
    Disclosure {
        id: String,
        title: String,
        open: bool,
        children: Vec<SurfaceNode>,
    },
    Stack {
        id: String,
        gap: SurfaceGap,
        children: Vec<SurfaceNode>,
    },
    Row {
        id: String,
        gap: SurfaceGap,
        wrap: bool,
        children: Vec<SurfaceNode>,
    },
    Section {
        id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        children: Vec<SurfaceNode>,
    },
    Card {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default)]
        tone: SurfaceTone,
        #[serde(
            default,
            rename = "backgroundImage",
            skip_serializing_if = "Option::is_none"
        )]
        background_image: Option<BackgroundImage>,
        children: Vec<SurfaceNode>,
    },
    Tabs {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<String>,
        tabs: Vec<TabItem>,
    },
    Divider {
        id: String,
    },
    Spacer {
        id: String,
        size: SurfaceSize,
    },
    Text {
        id: String,
        text: String,
        tone: SurfaceTone,
        size: SurfaceSize,
        bold: bool,
    },
    Rich {
        id: String,
        markdown: String,
    },
    Image {
        id: String,
        src: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        size: SurfaceSize,
    },
    Video {
        id: String,
        src: String,
        size: SurfaceSize,
        autoplay: bool,
        looped: bool,
        muted: bool,
        volume: f32,
        fit: VideoFit,
        #[serde(default, rename = "onEnd", skip_serializing_if = "Option::is_none")]
        on_end: Option<String>,
    },
    Icon {
        id: String,
        name: String,
        tone: SurfaceTone,
        size: SurfaceSize,
    },
    Badge {
        id: String,
        #[serde(default)]
        size: SurfaceSize,
        #[serde(
            default,
            rename = "previewFor",
            skip_serializing_if = "Option::is_none"
        )]
        preview_for: Option<String>,
        text: String,
        tone: SurfaceTone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    Kv {
        id: String,
        items: Vec<KvPair>,
    },
    Stat {
        id: String,
        label: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        tone: SurfaceTone,
    },
    Banner {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        text: String,
        tone: SurfaceTone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    Empty {
        id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
        #[serde(
            default,
            rename = "actionLabel",
            skip_serializing_if = "Option::is_none"
        )]
        action_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Progress {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
        indeterminate: bool,
    },
    List {
        id: String,
        items: Vec<ListItem>,
    },
    Table {
        id: String,
        columns: Vec<TableColumn>,
        rows: Vec<TableRow>,
    },
    GameGrid {
        id: String,
        #[serde(rename = "gameKeys")]
        game_keys: Vec<String>,
        #[serde(default, rename = "onSelect", skip_serializing_if = "Option::is_none")]
        on_select: Option<String>,
    },
    ExternalGrid {
        id: String,
        items: Vec<ExternalGridItem>,
        #[serde(default, rename = "onSelect", skip_serializing_if = "Option::is_none")]
        on_select: Option<String>,
    },
    Chart {
        id: String,
        kind: ChartKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        series: Vec<ChartSeries>,
    },
    Diff {
        id: String,
        items: Vec<DiffItem>,
    },
    TextInput {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    Search {
        id: String,
        name: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
        #[serde(default, rename = "onSubmit", skip_serializing_if = "Option::is_none")]
        on_submit: Option<String>,
    },
    Number {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        value: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    Switch {
        id: String,
        name: String,
        label: String,
        checked: bool,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    Select {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        options: Vec<SelectOption>,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    Segmented {
        id: String,
        #[serde(default)]
        variant: SegmentVariant,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        options: Vec<SelectOption>,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    Checkbox {
        id: String,
        name: String,
        label: String,
        checked: bool,
        disabled: bool,
        #[serde(default, rename = "onChange", skip_serializing_if = "Option::is_none")]
        on_change: Option<String>,
    },
    FolderPicker {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(rename = "pickId")]
        pick_id: String,
        #[serde(default, rename = "handleId", skip_serializing_if = "Option::is_none")]
        handle_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<String>,
        #[serde(default, rename = "onPick", skip_serializing_if = "Option::is_none")]
        on_pick: Option<String>,
    },
    FilePicker {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(rename = "pickId")]
        pick_id: String,
        #[serde(default, rename = "handleId", skip_serializing_if = "Option::is_none")]
        handle_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<String>,
        #[serde(default)]
        filters: Vec<String>,
        #[serde(default, rename = "onPick", skip_serializing_if = "Option::is_none")]
        on_pick: Option<String>,
    },
    Button {
        id: String,
        label: String,
        variant: ButtonVariant,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
        disabled: bool,
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm: Option<String>,
    },
    Link {
        id: String,
        label: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    Unsupported {
        id: String,
        #[serde(rename = "rawType")]
        raw_type: String,
    },
}
