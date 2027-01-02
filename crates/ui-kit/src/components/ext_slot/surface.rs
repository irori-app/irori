//! Native `irori-ui-kit` renderer for all 6 unified declarative extension
//! surfaces (`page`, `widget`, `dialog`, `wizard`, `sheet`, `overlay`) and
//! their 38 node types.

#[path = "surface_charts.rs"]
mod charts;
#[path = "surface_controls.rs"]
mod controls;
#[path = "surface_leaves.rs"]
mod leaves;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    rems,
};

use super::super::action_button::CapsuleBtnVariant;
use super::super::layout::{heading_xs, muted_xs, row_between};
use super::super::pill::{Pill, PillTone};
use super::super::section_card::SectionCard;
use crate::surface::hairline_color;

pub use self::charts::{
    ExtGameResolverFn, ExtImageResolverFn, ExtRichRendererFn, ExtSurfaceActionFn, ExtSurfaceEvent,
    ExtSurfaceRenderCtx, SurfaceBgImage, SurfaceChartKind, SurfaceChartSeries, SurfaceImageFit,
    SurfaceLayoutStyle, render_surface_chart, surface_icon_name,
};
pub use self::controls::{SurfaceOption, SurfaceSegmentVariant};

/// Pure UI-kit representation of one validated surface node.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtSurfaceNode {
    Layout {
        id: String,
        style: SurfaceLayoutStyle,
        background_image: Option<SurfaceBgImage>,
        children: Vec<ExtSurfaceNode>,
    },
    Disclosure {
        id: String,
        title: SharedString,
        open: bool,
        children: Vec<ExtSurfaceNode>,
    },
    Stack {
        gap_px: u16,
        children: Vec<ExtSurfaceNode>,
    },
    Row {
        gap_px: u16,
        wrap: bool,
        children: Vec<ExtSurfaceNode>,
    },
    Section {
        title: SharedString,
        description: Option<SharedString>,
        children: Vec<ExtSurfaceNode>,
    },
    Card {
        title: Option<SharedString>,
        tone: PillTone,
        background_image: Option<SurfaceBgImage>,
        children: Vec<ExtSurfaceNode>,
    },
    Tabs {
        id: String,
        active: Option<String>,
        tabs: Vec<(String, SharedString, Option<String>, Vec<ExtSurfaceNode>)>,
    },
    Divider,
    Spacer {
        rems_size: f32,
    },
    Text {
        text: SharedString,
        tone: PillTone,
        muted: bool,
        size: u8,
        bold: bool,
    },
    Rich {
        id: String,
        markdown: SharedString,
    },
    Image {
        src: String,
        alt: Option<SharedString>,
        height_rem: f32,
    },
    Video {
        src: String,
        height_rem: f32,
    },
    Icon {
        name: String,
        tone: PillTone,
        size: u8,
    },
    Badge {
        text: SharedString,
        tone: PillTone,
        icon: Option<String>,
    },
    Kv {
        items: Vec<(SharedString, SharedString, PillTone)>,
    },
    Stat {
        label: SharedString,
        value: SharedString,
        detail: Option<SharedString>,
        tone: PillTone,
    },
    Banner {
        title: Option<SharedString>,
        text: SharedString,
        tone: PillTone,
        icon: Option<String>,
    },
    Empty {
        id: String,
        title: SharedString,
        detail: Option<SharedString>,
        icon: Option<String>,
        action_label: Option<SharedString>,
        action: Option<String>,
    },
    Progress {
        label: Option<SharedString>,
        value: Option<f32>,
    },
    List {
        items: Vec<SurfaceListItem>,
    },
    Table {
        headers: Vec<SharedString>,
        rows: Vec<SurfaceTableRow>,
    },
    GameGrid {
        id: String,
        game_keys: Vec<String>,
        on_select: Option<String>,
    },
    ExternalGrid {
        id: String,
        items: Vec<SurfaceExternalItem>,
        on_select: Option<String>,
    },
    Chart {
        kind: SurfaceChartKind,
        title: Option<SharedString>,
        series: Vec<SurfaceChartSeries>,
    },
    Diff {
        items: Vec<(SharedString, SharedString, SharedString)>,
    },
    TextInput {
        id: String,
        name: String,
        label: Option<SharedString>,
        value: SharedString,
        placeholder: Option<SharedString>,
        disabled: bool,
        on_change: Option<String>,
    },
    Search {
        id: String,
        name: String,
        value: SharedString,
        placeholder: Option<SharedString>,
        on_submit: Option<String>,
    },
    Number {
        id: String,
        name: String,
        label: Option<SharedString>,
        value: f64,
        min: Option<f64>,
        max: Option<f64>,
        step: f64,
        disabled: bool,
        on_change: Option<String>,
    },
    Switch {
        id: String,
        name: String,
        label: SharedString,
        checked: bool,
        disabled: bool,
        on_change: Option<String>,
    },
    Select {
        id: String,
        name: String,
        label: Option<SharedString>,
        value: Option<String>,
        options: Vec<SurfaceOption>,
        disabled: bool,
        on_change: Option<String>,
    },
    Segmented {
        id: String,
        variant: SurfaceSegmentVariant,
        name: String,
        label: Option<SharedString>,
        value: Option<String>,
        options: Vec<SurfaceOption>,
        disabled: bool,
        on_change: Option<String>,
    },
    Checkbox {
        id: String,
        name: String,
        label: SharedString,
        checked: bool,
        disabled: bool,
        on_change: Option<String>,
    },
    FolderPicker {
        id: String,
        name: String,
        label: Option<SharedString>,
        pick_id: String,
        display: Option<SharedString>,
        on_pick: Option<String>,
    },
    FilePicker {
        id: String,
        name: String,
        label: Option<SharedString>,
        pick_id: String,
        display: Option<SharedString>,
        on_pick: Option<String>,
    },
    Button {
        id: String,
        label: SharedString,
        variant: CapsuleBtnVariant,
        icon: Option<String>,
        disabled: bool,
        action: String,
        confirm: Option<SharedString>,
    },
    Link {
        id: String,
        label: SharedString,
        url: String,
        icon: Option<String>,
    },
    Unsupported {
        raw_type: SharedString,
    },
}

/// Declarative list row for [`ExtSurfaceNode::List`].
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceListItem {
    pub id: String,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub badge: Option<SharedString>,
    pub tone: PillTone,
    pub icon: Option<String>,
    pub action: Option<String>,
}

/// Declarative external catalog item for [`ExtSurfaceNode::ExternalGrid`].
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceExternalItem {
    pub id: String,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub image: Option<String>,
    pub badge: Option<SharedString>,
}

/// Declarative empty-state fields for [`ExtSurfaceNode::Empty`].
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceEmptySpec {
    pub id: String,
    pub title: SharedString,
    pub detail: Option<SharedString>,
    pub icon: Option<String>,
    pub action_label: Option<SharedString>,
    pub action: Option<String>,
}

/// Declarative list item alias used internally.
pub type SurfaceTableRow = (String, Vec<SharedString>, Option<String>);

#[derive(Clone, Debug, PartialEq)]
pub enum ExtSurfaceSpec {
    Page {
        title: SharedString,
        max_width_px: Option<u16>,
        body: Vec<ExtSurfaceNode>,
    },
    Widget {
        body: Vec<ExtSurfaceNode>,
        actions: Vec<ExtSurfaceNode>,
    },
    Dialog {
        title: SharedString,
        body: Vec<ExtSurfaceNode>,
        footer: Vec<ExtSurfaceNode>,
    },
    Wizard {
        title: SharedString,
        step_index: usize,
        step_count: usize,
        step_title: SharedString,
        body: Vec<ExtSurfaceNode>,
        footer: Vec<ExtSurfaceNode>,
    },
    Sheet {
        title: SharedString,
        body: Vec<ExtSurfaceNode>,
    },
    Overlay {
        body: Vec<ExtSurfaceNode>,
        dismissible: bool,
        on_dismiss: Option<String>,
    },
}

/// Render any of the 6 unified declarative surfaces into native GPUI elements.
pub fn render_ext_surface(
    spec: &ExtSurfaceSpec,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    match spec {
        ExtSurfaceSpec::Page {
            title,
            max_width_px,
            body,
        } => {
            let max_w = f32::from(max_width_px.unwrap_or(920).clamp(320, 4096));
            v_flex()
                .w_full()
                .max_w(px(max_w))
                .mx_auto()
                .gap(rems(0.75))
                .child(heading_xs(title.clone(), cx))
                .children(body.iter().map(|n| render_node(n, rctx, cx)))
                .into_any_element()
        }
        ExtSurfaceSpec::Widget { body, actions } => {
            let mut col = v_flex().w_full().min_w_0().gap(rems(0.5));
            if !actions.is_empty() {
                col = col.child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(rems(0.3))
                        .children(actions.iter().map(|a| render_node(a, rctx, cx))),
                );
            }
            col.children(body.iter().map(|n| render_node(n, rctx, cx)))
                .into_any_element()
        }
        ExtSurfaceSpec::Dialog {
            title,
            body,
            footer,
        } => v_flex()
            .w_full()
            .gap(rems(0.75))
            .child(heading_xs(title.clone(), cx))
            .children(body.iter().map(|n| render_node(n, rctx, cx)))
            .when(!footer.is_empty(), |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .flex_wrap()
                        .gap(rems(0.4))
                        .children(footer.iter().map(|n| render_node(n, rctx, cx))),
                )
            })
            .into_any_element(),
        ExtSurfaceSpec::Wizard {
            title,
            step_index,
            step_count,
            step_title,
            body,
            footer,
        } => {
            let step_badge = format!("{}/{}", step_index + 1, (*step_count).max(1));
            v_flex()
                .w_full()
                .gap(rems(0.75))
                .child(
                    row_between()
                        .gap(rems(0.5))
                        .child(heading_xs(title.clone(), cx))
                        .child(Pill::tonal(step_badge.into(), PillTone::Primary).mono()),
                )
                .child(muted_xs(step_title.clone(), cx))
                .children(body.iter().map(|n| render_node(n, rctx, cx)))
                .when(!footer.is_empty(), |col| {
                    col.child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .flex_wrap()
                            .gap(rems(0.4))
                            .children(footer.iter().map(|n| render_node(n, rctx, cx))),
                    )
                })
                .into_any_element()
        }
        ExtSurfaceSpec::Sheet { title, body } => v_flex()
            .w_full()
            .gap(rems(0.75))
            .child(heading_xs(title.clone(), cx))
            .children(body.iter().map(|n| render_node(n, rctx, cx)))
            .into_any_element(),
        ExtSurfaceSpec::Overlay {
            body,
            dismissible,
            on_dismiss,
        } => {
            let cb = rctx.on_event.clone();
            let dismiss_act = on_dismiss.clone();
            v_flex()
                .w_full()
                .gap(rems(0.75))
                .p(rems(1.0))
                .rounded(rems(0.75))
                .bg(cx.theme().popover)
                .border_1()
                .border_color(hairline_color(cx))
                .when(*dismissible, |col| {
                    let dismiss_cb = cb.map(|c| {
                        let on_d = dismiss_act.clone();
                        Rc::new(move |_, w: &mut Window, cx: &mut App| {
                            c(ExtSurfaceEvent::DismissOverlay(on_d.clone()), w, cx);
                        }) as ExtSurfaceActionFn
                    });
                    col.child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .child(leaves::render_surface_button(
                                leaves::SurfaceBtnSpec {
                                    id: "ext-overlay-dismiss",
                                    label: &SharedString::new_static("×"),
                                    variant: CapsuleBtnVariant::Ghost,
                                    icon: Some("x"),
                                    disabled: false,
                                    action: dismiss_act.as_deref().unwrap_or("dismiss"),
                                    confirm: None,
                                },
                                &dismiss_cb,
                            )),
                    )
                })
                .children(body.iter().map(|n| render_node(n, rctx, cx)))
                .into_any_element()
        }
    }
}

pub(super) fn bg_layer(
    bg: &SurfaceBgImage,
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> Option<AnyElement> {
    let resolver = rctx.resolve_image.as_ref()?;
    let img = resolver(&bg.src, cx)?;
    Some(
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .opacity(bg.opacity.clamp(0.0, 1.0))
            .child(img.size_full().object_fit(bg.fit.into_gpui()))
            .into_any_element(),
    )
}

fn render_layout_node(
    style: &SurfaceLayoutStyle,
    background_image: Option<&SurfaceBgImage>,
    children: &[ExtSurfaceNode],
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let mut box_el: Div = if style.row { h_flex() } else { v_flex() }
        .relative()
        .min_w_0()
        .gap(px(f32::from(style.gap_px)))
        .p(px(f32::from(style.padding_px)));
    if style.wrap {
        box_el = box_el.flex_wrap();
    }
    box_el = match style.align {
        1 => box_el.items_start(),
        2 => box_el.items_center(),
        3 => box_el.items_end(),
        _ => box_el,
    };
    box_el = match style.justify {
        1 => box_el.justify_center(),
        2 => box_el.justify_end(),
        3 => box_el.justify_between(),
        _ => box_el,
    };
    if let Some(mw) = style.max_width_px {
        box_el = box_el.max_w(px(f32::from(mw)));
    }
    if let Some(mh) = style.min_height_px {
        box_el = box_el.min_h(px(f32::from(mh)));
    }
    if style.grow > 0 {
        box_el = box_el.flex_1();
    }
    box_el = match style.background {
        1 => box_el.bg(cx.theme().secondary.opacity(0.6)),
        2 => box_el.bg(cx.theme().popover),
        3 => box_el.bg(cx.theme().primary.opacity(0.12)),
        _ => box_el,
    };
    if style.border {
        box_el = box_el.border_1().border_color(hairline_color(cx));
    }
    if let Some(r) = style.radius_px {
        box_el = box_el.rounded(px(f32::from(r)));
    }
    if let Some(bg) = background_image
        && let Some(layer) = bg_layer(bg, rctx, cx)
    {
        box_el = box_el.overflow_hidden().child(layer);
    }
    for child in children {
        let rendered = render_node(child, rctx, cx);
        box_el = match style.min_item_width {
            Some(min_w) => box_el.child(div().flex_1().min_w(px(f32::from(min_w))).child(rendered)),
            None => box_el.child(rendered),
        };
    }
    box_el.into_any_element()
}

fn render_tabs_node(
    id: &str,
    active: Option<&str>,
    tabs: &[(String, SharedString, Option<String>, Vec<ExtSurfaceNode>)],
    rctx: &ExtSurfaceRenderCtx,
    cx: &mut App,
) -> AnyElement {
    let current = rctx
        .active_tabs
        .get(id)
        .map(String::as_str)
        .or(active)
        .or_else(|| tabs.first().map(|(tid, _, _, _)| tid.as_str()));
    let bar = h_flex()
        .flex_wrap()
        .gap(rems(0.3))
        .children(tabs.iter().enumerate().map(|(i, (tid, lbl, icon, _))| {
            let is_active = current == Some(tid.as_str());
            let cb = rctx.on_event.clone();
            let nid = id.to_owned();
            let tab_id = tid.clone();
            let btn_id = format!("{id}-tab-{i}");
            let tab_cb = cb.map(|c| {
                let nid = nid.clone();
                let tid = tab_id.clone();
                Rc::new(move |_, w: &mut Window, cx: &mut App| {
                    c(
                        ExtSurfaceEvent::TabSelected {
                            node_id: nid.clone(),
                            tab_id: tid.clone(),
                        },
                        w,
                        cx,
                    );
                }) as ExtSurfaceActionFn
            });
            leaves::render_surface_button(
                leaves::SurfaceBtnSpec {
                    id: &btn_id,
                    label: lbl,
                    variant: if is_active {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Ghost
                    },
                    icon: icon.as_deref(),
                    disabled: false,
                    action: &tab_id,
                    confirm: None,
                },
                &tab_cb,
            )
        }));
    let body = tabs
        .iter()
        .find(|(tid, _, _, _)| current == Some(tid.as_str()))
        .or_else(|| tabs.first())
        .map(|(_, _, _, nodes)| {
            v_flex()
                .w_full()
                .gap(rems(0.45))
                .children(nodes.iter().map(|n| render_node(n, rctx, cx)))
                .into_any_element()
        })
        .unwrap_or_else(|| div().into_any_element());
    v_flex()
        .w_full()
        .gap(rems(0.5))
        .child(bar)
        .child(body)
        .into_any_element()
}

fn render_node(node: &ExtSurfaceNode, rctx: &ExtSurfaceRenderCtx, cx: &mut App) -> AnyElement {
    match node {
        ExtSurfaceNode::Layout {
            style,
            background_image,
            children,
            ..
        } => render_layout_node(style, background_image.as_ref(), children, rctx, cx),
        ExtSurfaceNode::Disclosure {
            id,
            title,
            open,
            children,
        } => {
            let is_open = *open ^ rctx.toggled_disclosures.contains(id);
            let cb = rctx.on_event.clone();
            let node_id = id.clone();
            let chevron = if is_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            let header = h_flex()
                .id(ElementId::Name(SharedString::from(format!("{id}-hdr"))))
                .w_full()
                .items_center()
                .gap(rems(0.4))
                .py(rems(0.25))
                .cursor_pointer()
                .child(Icon::new(chevron).xsmall().flex_shrink_0())
                .child(heading_xs(title.clone(), cx))
                .on_click(move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(
                            ExtSurfaceEvent::DisclosureToggled {
                                node_id: node_id.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                });
            let mut col = v_flex().w_full().min_w_0().gap(rems(0.35)).child(header);
            if is_open {
                col = col.child(
                    v_flex()
                        .w_full()
                        .pl(rems(0.85))
                        .gap(rems(0.4))
                        .children(children.iter().map(|c| render_node(c, rctx, cx))),
                );
            }
            col.into_any_element()
        }
        ExtSurfaceNode::Stack { gap_px, children } => v_flex()
            .w_full()
            .min_w_0()
            .gap(px(f32::from(*gap_px)))
            .children(children.iter().map(|c| render_node(c, rctx, cx)))
            .into_any_element(),
        ExtSurfaceNode::Row {
            gap_px,
            wrap,
            children,
        } => h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(f32::from(*gap_px)))
            .when(*wrap, |el| el.flex_wrap())
            .children(children.iter().map(|c| render_node(c, rctx, cx)))
            .into_any_element(),
        ExtSurfaceNode::Section {
            title,
            description,
            children,
        } => {
            let mut col = v_flex()
                .w_full()
                .min_w_0()
                .gap(rems(0.4))
                .child(heading_xs(title.clone(), cx));
            if let Some(desc) = description {
                col = col.child(muted_xs(desc.clone(), cx));
            }
            col.children(children.iter().map(|c| render_node(c, rctx, cx)))
                .into_any_element()
        }
        ExtSurfaceNode::Card {
            title,
            background_image,
            children,
            ..
        } => {
            let mut card = SectionCard::new().padded(true);
            if let Some(t) = title {
                card = card.title(t.clone());
            }
            let rows = children.iter().map(|c| render_node(c, rctx, cx)).collect();
            let el = card.rows(rows);
            if let Some(bg) = background_image
                && let Some(layer) = bg_layer(bg, rctx, cx)
            {
                div()
                    .relative()
                    .w_full()
                    .rounded(rems(0.6))
                    .overflow_hidden()
                    .child(layer)
                    .child(el)
                    .into_any_element()
            } else {
                el.into_any_element()
            }
        }
        ExtSurfaceNode::Tabs { id, active, tabs } => {
            render_tabs_node(id, active.as_deref(), tabs, rctx, cx)
        }
        other => leaves::render_leaf_node(other, rctx, cx),
    }
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
