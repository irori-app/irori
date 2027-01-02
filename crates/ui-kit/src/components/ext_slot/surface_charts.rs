//! Native GPUI chart renderers (`bar`, `line`, `donut`, `sparkline`) for
//! unified declarative extension surfaces.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Hsla, Img, IntoElement as _, ObjectFit, ParentElement as _, SharedString,
    Styled as _, Window, div, px, relative, rems,
};

use crate::components::layout::{heading_xs, muted_xs, row_between};
use crate::components::pill::{Pill, PillTone};

/// User interaction emitted by a rendered unified declarative surface.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtSurfaceEvent {
    Action {
        action: String,
        confirm: Option<SharedString>,
    },
    Link(String),
    Toggle {
        name: String,
        action: Option<String>,
        value: bool,
    },
    Number {
        name: String,
        action: Option<String>,
        value: f64,
    },
    Select {
        name: String,
        action: Option<String>,
        value: String,
    },
    TextEdit {
        name: String,
        action: Option<String>,
        value: String,
    },
    Pick {
        name: String,
        pick_id: String,
        is_file: bool,
        action: Option<String>,
    },
    TabSelected {
        node_id: String,
        tab_id: String,
    },
    DisclosureToggled {
        node_id: String,
    },
    GameSelected {
        action: String,
        game_key: String,
    },
    ExternalSelected {
        action: String,
        item_id: String,
    },
    DismissOverlay(Option<String>),
}

/// Callback invoked when a user interacts with a declarative surface.
pub type ExtSurfaceActionFn = Rc<dyn Fn(ExtSurfaceEvent, &mut Window, &mut App)>;
/// Optional host image resolver (`src` -> native GPUI [`Img`], backed by `LruImageCache`).
pub type ExtImageResolverFn = Rc<dyn Fn(&str, &mut App) -> Option<Img>>;
/// Optional host Markdown renderer (`(node_id, markdown)` -> native rich-text element).
pub type ExtRichRendererFn = Rc<dyn Fn(&str, &str, &mut App) -> AnyElement>;
/// Optional host game-card resolver (`game_key` -> `(title, optional cover Img)`).
pub type ExtGameResolverFn = Rc<dyn Fn(&str, &mut App) -> Option<(SharedString, Option<Img>)>>;

/// Host-supplied resolvers and local toggle state passed to `render_ext_surface`.
#[derive(Clone, Default)]
pub struct ExtSurfaceRenderCtx {
    pub on_event: Option<ExtSurfaceActionFn>,
    pub resolve_image: Option<ExtImageResolverFn>,
    pub render_rich: Option<ExtRichRendererFn>,
    pub resolve_game: Option<ExtGameResolverFn>,
    /// Local disclosure IDs flipped from their initial `open` state without calling JS.
    pub toggled_disclosures: BTreeSet<String>,
    /// Active tab overrides keyed by `Tabs.id`.
    pub active_tabs: BTreeMap<String, String>,
}

/// Image crop/scale fit mode for declarative background images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceImageFit {
    #[default]
    Cover,
    Contain,
    Fill,
}

impl SurfaceImageFit {
    pub(super) fn into_gpui(self) -> ObjectFit {
        match self {
            Self::Cover => ObjectFit::Cover,
            Self::Contain => ObjectFit::Contain,
            Self::Fill => ObjectFit::Fill,
        }
    }
}

/// Pure UI-kit background image specification.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceBgImage {
    pub src: String,
    pub fit: SurfaceImageFit,
    pub opacity: f32,
}

/// Pure UI-kit layout style for `ExtSurfaceNode::Layout`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SurfaceLayoutStyle {
    pub row: bool,
    pub wrap: bool,
    pub align: u8,
    pub justify: u8,
    pub min_item_width: Option<u16>,
    pub gap_px: u16,
    pub padding_px: u16,
    pub max_width_px: Option<u16>,
    pub min_height_px: Option<u16>,
    pub grow: u16,
    pub basis_px: Option<u16>,
    pub background: u8,
    pub border: bool,
    pub radius_px: Option<u16>,
}

/// Map a validated declarative icon name onto a native [`IconName`].
pub fn surface_icon_name(name: &str) -> IconName {
    match name {
        "alert" | "alert-circle" => IconName::CircleAlert,
        "alert-triangle" => IconName::TriangleAlert,
        "archive" | "file" => IconName::FileArchive,
        "arrow-left" | "chevron-left" => IconName::ChevronLeft,
        "arrow-right" => IconName::ArrowRight,
        "chevron-right" => IconName::ChevronRight,
        "chevron-down" | "arrow-down" => IconName::ChevronDown,
        "chevron-up" | "arrow-up" => IconName::ChevronUp,
        "award" | "trophy" => IconName::Trophy,
        "check" => IconName::Check,
        "check-circle" => IconName::CircleCheck,
        "cloud" => IconName::Cloud,
        "cog" | "settings" => IconName::Settings,
        "sliders" | "wrench" => IconName::Settings2,
        "copy" => IconName::Copy,
        "download" => IconName::Download,
        "external-link" | "link" => IconName::ExternalLink,
        "eye" => IconName::Eye,
        "folder" | "folder-open" | "folder-plus" => IconName::FolderOpen,
        "gamepad" => IconName::Gamepad2,
        "globe" => IconName::Globe,
        "grid" => IconName::LayoutGrid,
        "help" => IconName::CircleQuestionMark,
        "image" => IconName::Image,
        "info" => IconName::Info,
        "layers" => IconName::Layers,
        "log-in" => IconName::LogIn,
        "log-out" => IconName::LogOut,
        "monitor" => IconName::Monitor,
        "package" | "box" => IconName::Package,
        "palette" => IconName::Palette,
        "play" => IconName::Play,
        "plus" => IconName::Plus,
        "puzzle" => IconName::Puzzle,
        "refresh" | "sync" => IconName::RefreshCw,
        "search" => IconName::Search,
        "shield" => IconName::Shield,
        "sparkle" => IconName::Sparkles,
        "star" | "heart" => IconName::Star,
        "tag" => IconName::Tags,
        "trash" => IconName::Trash,
        "undo" => IconName::Undo2,
        "x" => IconName::X,
        _ => IconName::Puzzle,
    }
}

/// Chart visualization mode for declarative surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceChartKind {
    Bar,
    Line,
    Donut,
    Sparkline,
}

/// One series in a declarative surface chart.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceChartSeries {
    pub label: SharedString,
    pub points: Vec<(SharedString, f64)>,
    pub tone: PillTone,
}

fn tone_color(tone: PillTone, idx: usize, cx: &App) -> Hsla {
    if let Some(c) = tone.accent(cx) {
        return c;
    }
    let theme = cx.theme();
    match idx % 4 {
        0 => theme.primary,
        1 => theme.info,
        2 => theme.success,
        _ => theme.warning,
    }
}

/// Render a declarative chart (`bar`, `line`, `donut`, or `sparkline`) using
/// native GPUI primitives and theme tokens.
pub fn render_surface_chart(
    kind: SurfaceChartKind,
    title: Option<&SharedString>,
    series: &[SurfaceChartSeries],
    cx: &App,
) -> AnyElement {
    let mut root = v_flex().w_full().min_w_0().gap(rems(0.45));
    if let Some(t) = title {
        root = root.child(heading_xs(t.clone(), cx));
    }
    let body = match kind {
        SurfaceChartKind::Bar => render_bar(series, cx),
        SurfaceChartKind::Line => render_line(series, cx),
        SurfaceChartKind::Donut => render_donut(series, cx),
        SurfaceChartKind::Sparkline => render_sparkline(series, cx),
    };
    root.child(body).into_any_element()
}

fn render_bar(series: &[SurfaceChartSeries], cx: &App) -> AnyElement {
    let Some(first) = series.first() else {
        return div().into_any_element();
    };
    let max_v = first
        .points
        .iter()
        .map(|(_, v)| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let color = tone_color(first.tone, 0, cx);
    h_flex()
        .w_full()
        .h(rems(7.5))
        .items_end()
        .gap(rems(0.4))
        .children(first.points.iter().map(|(label, val)| {
            let clean = if val.is_finite() { val.max(0.0) } else { 0.0 };
            let frac = ((clean / max_v) as f32).clamp(0.06, 1.0);
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_end()
                .items_center()
                .gap(rems(0.2))
                .child(
                    div()
                        .w_full()
                        .h(relative(frac))
                        .rounded_t(rems(0.25))
                        .bg(color),
                )
                .child(muted_xs(label.clone(), cx))
        }))
        .into_any_element()
}

fn render_line(series: &[SurfaceChartSeries], cx: &App) -> AnyElement {
    let max_v = series
        .iter()
        .flat_map(|s| s.points.iter().map(|(_, v)| *v))
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let mut col = v_flex().w_full().min_w_0().gap(rems(0.4));
    for (si, s) in series.iter().enumerate() {
        let color = tone_color(s.tone, si, cx);
        let plot = h_flex()
            .w_full()
            .h(rems(4.5))
            .items_end()
            .gap(px(3.))
            .children(s.points.iter().map(|(_, val)| {
                let clean = if val.is_finite() { val.max(0.0) } else { 0.0 };
                let frac = ((clean / max_v) as f32).clamp(0.05, 1.0);
                v_flex()
                    .flex_1()
                    .h_full()
                    .justify_end()
                    .items_center()
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(color))
                    .child(div().w(px(2.)).h(relative(frac)).bg(color.opacity(0.35)))
            }));
        col = col.child(
            v_flex()
                .w_full()
                .gap(rems(0.2))
                .child(muted_xs(s.label.clone(), cx))
                .child(plot),
        );
    }
    col.into_any_element()
}

fn render_donut(series: &[SurfaceChartSeries], cx: &App) -> AnyElement {
    let Some(first) = series.first() else {
        return div().into_any_element();
    };
    let total: f64 = first
        .points
        .iter()
        .map(|(_, v)| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .sum();
    let denom = if total > 0.0 { total } else { 1.0 };
    let bar = h_flex()
        .w_full()
        .h(rems(0.85))
        .rounded_full()
        .overflow_hidden()
        .bg(cx.theme().muted.opacity(0.4))
        .children(first.points.iter().enumerate().map(|(i, (_, val))| {
            let clean = if val.is_finite() { val.max(0.0) } else { 0.0 };
            let frac = ((clean / denom) as f32).clamp(0.02, 1.0);
            div()
                .h_full()
                .w(relative(frac))
                .bg(tone_color(PillTone::Neutral, i, cx))
        }));
    let legend = v_flex()
        .w_full()
        .gap(rems(0.25))
        .children(first.points.iter().enumerate().map(|(i, (label, val))| {
            let clean = if val.is_finite() { val.max(0.0) } else { 0.0 };
            let pct = ((clean / denom) * 100.0).round() as u32;
            let dot = div()
                .w(rems(0.55))
                .h(rems(0.55))
                .rounded_full()
                .flex_shrink_0()
                .bg(tone_color(PillTone::Neutral, i, cx));
            row_between()
                .gap(rems(0.5))
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap(rems(0.35))
                        .child(dot)
                        .child(muted_xs(label.clone(), cx)),
                )
                .child(Pill::neutral(format!("{pct}%").into()).mono())
        }));
    v_flex()
        .w_full()
        .gap(rems(0.5))
        .child(bar)
        .child(legend)
        .into_any_element()
}

fn render_sparkline(series: &[SurfaceChartSeries], cx: &App) -> AnyElement {
    let Some(first) = series.first() else {
        return div().into_any_element();
    };
    let max_v = first
        .points
        .iter()
        .map(|(_, v)| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let color = tone_color(first.tone, 0, cx);
    h_flex()
        .w_full()
        .h(rems(2.2))
        .items_end()
        .gap(px(2.))
        .children(first.points.iter().map(|(_, val)| {
            let clean = if val.is_finite() { val.max(0.0) } else { 0.0 };
            let frac = ((clean / max_v) as f32).clamp(0.08, 1.0);
            div()
                .flex_1()
                .h(relative(frac))
                .rounded_t(px(2.))
                .bg(color.opacity(0.85))
        }))
        .into_any_element()
}
