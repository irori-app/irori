//! Direct zero-copy GPUI renderer and modal host for unified declarative
//! extension surfaces (`page`, `widget`, `dialog`, `wizard`, `sheet`, `overlay`).

#[path = "surface_render_controls.rs"]
mod controls;
#[path = "surface_render_leaves.rs"]
mod leaves;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, Hsla, Img,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px, rems,
};
use irori_core::{GameId, Runner};
use irori_extensions::ui_slot::surface::{
    BackgroundFit, BackgroundImage, DialogWidth, ExtSurface, LayoutAlign, LayoutBackground,
    LayoutDirection, LayoutJustify, LayoutStyle, SurfaceEffect, SurfaceFrame, SurfaceNode,
    SurfaceNodeKind as K, SurfaceTone, WizardStep,
};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{ModalShellSpec, PillTone, art_img, art_img_path, open_modal_shell};
use irori_ui::models;
use irori_ui::surface::hairline_color;

pub(crate) use controls::surface_icon_name;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ExtSurfaceEvent {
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

pub(crate) type ExtSurfaceActionFn = Rc<dyn Fn(ExtSurfaceEvent, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub(super) struct RenderCtx {
    pub on_event: Option<ExtSurfaceActionFn>,
    pub assets: Rc<HashMap<String, PathBuf>>,
    pub toggled_disclosures: BTreeSet<String>,
    pub active_tabs: BTreeMap<String, String>,
}

pub(super) fn emit(rctx: &RenderCtx, ev: ExtSurfaceEvent, w: &mut Window, cx: &mut App) {
    if let Some(cb) = &rctx.on_event {
        cb(ev, w, cx);
    }
}

pub(super) fn on_emit(
    rctx: &RenderCtx,
    ev: ExtSurfaceEvent,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let rc = rctx.clone();
    move |_, w, cx| emit(&rc, ev.clone(), w, cx)
}

pub(super) fn slot_eid(s: impl Into<SharedString>) -> ElementId {
    ElementId::Name(s.into())
}

pub(super) fn vcol(gap: f32) -> Div {
    v_flex().w_full().min_w_0().gap(rems(gap))
}

pub(super) fn hrow(gap: f32) -> Div {
    h_flex().w_full().min_w_0().gap(rems(gap))
}

pub(super) fn txt_sm(text: impl Into<SharedString>, color: Hsla, bold: bool) -> Div {
    let d = div()
        .min_w_0()
        .truncate()
        .text_sm()
        .text_color(color)
        .child(text.into());
    if bold { d.font_medium() } else { d }
}

pub(super) fn tone_pill(t: SurfaceTone) -> PillTone {
    match t {
        SurfaceTone::Neutral | SurfaceTone::Muted => PillTone::Neutral,
        SurfaceTone::Accent => PillTone::Primary,
        SurfaceTone::Success => PillTone::Success,
        SurfaceTone::Warning => PillTone::Warning,
        SurfaceTone::Danger => PillTone::Danger,
    }
}

pub(super) fn resolve_image(src: &str, rctx: &RenderCtx, cx: &mut App) -> Option<Img> {
    if let Some(k) = src.strip_prefix("game-art:") {
        return resolve_game_art(k, false, cx);
    }
    if let Some(k) = src.strip_prefix("game-hero:") {
        return resolve_game_art(k, true, cx);
    }
    if let Some(path) = rctx.assets.get(src) {
        return art_img_path(path, 360, true, cx);
    }
    src.starts_with("https://")
        .then(|| art_img(src, 360, true, cx))
        .flatten()
}

pub(super) fn resolve_game_card(key: &str, cx: &mut App) -> Option<(SharedString, Option<Img>)> {
    let (store, app_name) = key.split_once(':')?;
    let id = GameId::new(Runner::from_id(store)?, app_name);
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(&id)?.clone();
    if game.store_hidden || lib.user.hidden.contains(key) {
        return None;
    }
    let img = game.cover_art().and_then(|u| art_img(u, 220, false, cx));
    Some((game.title.clone().into(), img))
}

fn resolve_game_art(key: &str, hero: bool, cx: &mut App) -> Option<Img> {
    let (store, app_name) = key.split_once(':')?;
    let id = GameId::new(Runner::from_id(store)?, app_name);
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(&id)?.clone();
    if game.store_hidden || lib.user.hidden.contains(key) {
        return None;
    }
    let url = if hero {
        game.hero_art()
    } else {
        game.cover_art()
    }?;
    art_img(url, if hero { 640 } else { 240 }, false, cx)
}

fn wrap_bg(inner: Div, bg: Option<&BackgroundImage>, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let Some(bg) = bg else {
        return inner.into_any_element();
    };
    let Some(img) = resolve_image(&bg.src, rctx, cx) else {
        return inner.into_any_element();
    };
    let fit = match bg.fit {
        BackgroundFit::Cover => ObjectFit::Cover,
        BackgroundFit::Contain => ObjectFit::Contain,
        BackgroundFit::Fill => ObjectFit::Fill,
    };
    div()
        .relative()
        .w_full()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .inset_0()
                .opacity(bg.opacity.clamp(0.0, 1.0))
                .child(img.size_full().object_fit(fit)),
        )
        .child(inner.relative())
        .into_any_element()
}

fn render_footer(nodes: &[SurfaceNode], rctx: &RenderCtx, cx: &mut App) -> Option<AnyElement> {
    (!nodes.is_empty()).then(|| {
        hrow(0.5)
            .pt(rems(0.5))
            .border_t_1()
            .border_color(hairline_color(cx))
            .justify_end()
            .children(render_nodes(nodes, rctx, cx))
            .into_any_element()
    })
}

pub(super) fn render_surface(surface: &ExtSurface, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match surface {
        ExtSurface::Page {
            title,
            max_width,
            body,
        } => {
            let mut col = vcol(0.75)
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(title.clone()),
                )
                .children(render_nodes(body, rctx, cx));
            if let Some(mw) = max_width {
                col = col.max_w(px(f32::from(*mw)));
            }
            col.into_any_element()
        }
        ExtSurface::Sheet { title, body } => vcol(0.75)
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(title.clone()),
            )
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
        ExtSurface::Dialog { body, footer, .. } => vcol(0.75)
            .children(render_nodes(body, rctx, cx))
            .children(render_footer(footer, rctx, cx))
            .into_any_element(),
        ExtSurface::Wizard {
            steps,
            current_step,
            ..
        } => {
            let step: Option<&WizardStep> = steps.get(*current_step).or_else(|| steps.first());
            let dots = h_flex()
                .gap(rems(0.3))
                .items_center()
                .children((0..steps.len()).map(|i| {
                    div()
                        .h(rems(0.35))
                        .w(rems(if i == *current_step { 1.4 } else { 0.45 }))
                        .rounded_full()
                        .bg(if i <= *current_step {
                            theme.primary
                        } else {
                            theme.muted
                        })
                }));
            vcol(0.75)
                .child(
                    row_between()
                        .child(heading_xs(
                            step.map_or_else(SharedString::default, |s| s.title.clone().into()),
                            cx,
                        ))
                        .child(dots),
                )
                .children(step.map_or_else(Vec::new, |s| render_nodes(&s.body, rctx, cx)))
                .children(step.and_then(|s| render_footer(&s.footer, rctx, cx)))
                .into_any_element()
        }
        ExtSurface::Widget { body, actions } => vcol(0.5)
            .when(!actions.is_empty(), |r| {
                r.child(
                    hrow(0.35)
                        .justify_end()
                        .children(render_nodes(actions, rctx, cx)),
                )
            })
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
        ExtSurface::Overlay {
            body,
            dismissible,
            on_dismiss,
        } => vcol(0.75)
            .when(*dismissible, |r| {
                r.child(
                    h_flex().w_full().justify_end().child(
                        div()
                            .id("ext-overlay-dismiss")
                            .cursor_pointer()
                            .p(rems(0.25))
                            .rounded_full()
                            .hover(|s| s.bg(theme.muted.opacity(0.4)))
                            .on_click(on_emit(
                                rctx,
                                ExtSurfaceEvent::DismissOverlay(on_dismiss.clone()),
                            ))
                            .child(
                                Icon::new(IconName::X)
                                    .small()
                                    .text_color(theme.muted_foreground),
                            ),
                    ),
                )
            })
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
    }
}

fn render_nodes(nodes: &[SurfaceNode], rctx: &RenderCtx, cx: &mut App) -> Vec<AnyElement> {
    nodes.iter().map(|n| render_node(n, rctx, cx)).collect()
}

fn render_layout(
    style: &LayoutStyle,
    bg: Option<&BackgroundImage>,
    children: &[SurfaceNode],
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let mut el = if style.direction == LayoutDirection::Row {
        h_flex()
    } else {
        v_flex()
    }
    .w_full()
    .min_w_0()
    .gap(px(f32::from(style.gap)))
    .when(style.wrap, |e| e.flex_wrap())
    .when(style.padding > 0, |e| e.p(px(f32::from(style.padding))))
    .when(style.grow > 0, |e| e.flex_1())
    .when(style.border, |e| {
        e.border_1().border_color(hairline_color(cx))
    })
    .when_some(style.max_width, |e, mw| e.max_w(px(f32::from(mw))))
    .when_some(style.min_height, |e, mh| e.min_h(px(f32::from(mh))))
    .when_some(style.basis, |e, b| e.w(px(f32::from(b))))
    .when_some(style.radius, |e, r| e.rounded(px(f32::from(r))));
    el = match style.align {
        LayoutAlign::Start => el.items_start(),
        LayoutAlign::Center => el.items_center(),
        LayoutAlign::End => el.items_end(),
        LayoutAlign::Stretch => el,
    };
    el = match style.justify {
        LayoutJustify::Start => el.justify_start(),
        LayoutJustify::Center => el.justify_center(),
        LayoutJustify::End => el.justify_end(),
        LayoutJustify::Between => el.justify_between(),
    };
    el = match style.background {
        LayoutBackground::Panel => el.bg(theme.secondary.opacity(0.65)),
        LayoutBackground::Card => el.bg(theme.secondary),
        LayoutBackground::Accent => el.bg(theme.primary.opacity(0.12)),
        LayoutBackground::None => el,
    };
    let items = render_nodes(children, rctx, cx);
    el = match style.min_item_width {
        Some(min_w) => el.children(
            items
                .into_iter()
                .map(|c| div().flex_1().min_w(px(f32::from(min_w))).child(c)),
        ),
        None => el.children(items),
    };
    wrap_bg(el, bg, rctx, cx)
}

fn render_node(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match &node.kind {
        K::Layout {
            style,
            background_image,
            children,
        } => render_layout(style, background_image.as_ref(), children, rctx, cx),
        K::Stack { gap, children } => v_flex()
            .w_full()
            .min_w_0()
            .gap(px(f32::from(gap.pixels())))
            .children(render_nodes(children, rctx, cx))
            .into_any_element(),
        K::Row {
            gap,
            wrap,
            children,
        } => h_flex()
            .w_full()
            .min_w_0()
            .gap(px(f32::from(gap.pixels())))
            .when(*wrap, |r| r.flex_wrap())
            .children(render_nodes(children, rctx, cx))
            .into_any_element(),
        K::Disclosure {
            title,
            open,
            children,
        } => {
            let is_open = *open ^ rctx.toggled_disclosures.contains(&node.id);
            v_flex()
                .w_full()
                .min_w_0()
                .rounded(rems(0.55))
                .border_1()
                .border_color(hairline_color(cx))
                .overflow_hidden()
                .child(
                    h_flex()
                        .id(slot_eid(format!("disc-{}", node.id)))
                        .w_full()
                        .px(rems(0.65))
                        .py(rems(0.45))
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.muted.opacity(0.35)))
                        .on_click(on_emit(
                            rctx,
                            ExtSurfaceEvent::DisclosureToggled {
                                node_id: node.id.clone(),
                            },
                        ))
                        .child(txt_sm(title.clone(), theme.foreground, true))
                        .child(
                            Icon::new(if is_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(theme.muted_foreground),
                        ),
                )
                .when(is_open, |c| {
                    c.child(
                        vcol(0.45)
                            .px(rems(0.65))
                            .pb(rems(0.6))
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .children(render_nodes(children, rctx, cx)),
                    )
                })
                .into_any_element()
        }
        K::Section {
            title,
            description,
            children,
        } => vcol(0.4)
            .child(heading_xs(title.clone(), cx))
            .when_some(description.clone(), |c, d| c.child(muted_xs(d, cx)))
            .children(render_nodes(children, rctx, cx))
            .into_any_element(),
        K::Card {
            title,
            tone,
            background_image,
            children,
        } => {
            let border = tone_pill(*tone)
                .accent(cx)
                .map_or_else(|| hairline_color(cx), |c| c.opacity(0.35));
            let inner = vcol(0.5)
                .p(rems(0.75))
                .rounded(rems(0.75))
                .bg(theme.secondary.opacity(0.72))
                .border_1()
                .border_color(border)
                .when_some(title.clone(), |c, t| c.child(heading_xs(t, cx)))
                .children(render_nodes(children, rctx, cx));
            wrap_bg(inner, background_image.as_ref(), rctx, cx)
        }
        K::Tabs { active, tabs } => render_tabs(&node.id, active.as_deref(), tabs, rctx, cx),
        _ => leaves::render_leaf(node, rctx, cx),
    }
}

fn render_tabs(
    id: &str,
    active: Option<&str>,
    tabs: &[irori_extensions::ui_slot::surface::TabItem],
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let cur = rctx
        .active_tabs
        .get(id)
        .map(String::as_str)
        .or(active)
        .or_else(|| tabs.first().map(|t| t.id.as_str()));
    let bar = hrow(0.25).flex_wrap().children(tabs.iter().map(|t| {
        let sel = cur == Some(t.id.as_str());
        h_flex()
            .id(slot_eid(format!("tab-{id}-{}", t.id)))
            .px(rems(0.65))
            .py(rems(0.3))
            .rounded_full()
            .gap(rems(0.3))
            .items_center()
            .cursor_pointer()
            .border_1()
            .text_xs()
            .font_medium()
            .border_color(if sel {
                theme.primary.opacity(0.5)
            } else {
                hairline_color(cx)
            })
            .bg(if sel {
                theme.primary.opacity(0.14)
            } else {
                theme.transparent
            })
            .text_color(if sel {
                theme.primary
            } else {
                theme.muted_foreground
            })
            .on_click(on_emit(
                rctx,
                ExtSurfaceEvent::TabSelected {
                    node_id: id.to_owned(),
                    tab_id: t.id.clone(),
                },
            ))
            .when_some(t.icon.as_deref(), |r, ic| {
                r.child(Icon::new(surface_icon_name(ic)).xsmall().flex_shrink_0())
            })
            .child(t.label.clone())
    }));
    let body = tabs
        .iter()
        .find(|t| cur == Some(t.id.as_str()))
        .or_else(|| tabs.first())
        .map(|t| render_nodes(&t.body, rctx, cx))
        .unwrap_or_default();
    vcol(0.5).child(bar).children(body).into_any_element()
}

pub(crate) struct ExtSurfaceView {
    pub frame: SurfaceFrame,
    assets: Rc<HashMap<String, PathBuf>>,
    toggled_disclosures: BTreeSet<String>,
    active_tabs: BTreeMap<String, String>,
    on_event: Option<ExtSurfaceActionFn>,
}

impl ExtSurfaceView {
    pub fn new(
        frame: SurfaceFrame,
        resolved_assets: HashMap<String, PathBuf>,
        on_event: Option<ExtSurfaceActionFn>,
    ) -> Self {
        Self {
            frame,
            assets: Rc::new(resolved_assets),
            toggled_disclosures: BTreeSet::new(),
            active_tabs: BTreeMap::new(),
            on_event,
        }
    }
    pub(crate) fn update_frame(&mut self, next: SurfaceFrame, cx: &mut Context<Self>) {
        self.frame = next;
        cx.notify();
    }
    pub(crate) fn pending_effects(&self) -> &[SurfaceEffect] {
        &self.frame.effects
    }
}

impl Render for ExtSurfaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (weak, outer) = (cx.entity().downgrade(), self.on_event.clone());
        let on_event: ExtSurfaceActionFn = Rc::new(move |ev, w, cx| {
            match &ev {
                ExtSurfaceEvent::DisclosureToggled { node_id } => {
                    if let Some(ent) = weak.upgrade() {
                        let nid = node_id.clone();
                        ent.update(cx, |this, cx| {
                            if !this.toggled_disclosures.remove(&nid) {
                                this.toggled_disclosures.insert(nid);
                            }
                            cx.notify();
                        });
                    }
                }
                ExtSurfaceEvent::TabSelected { node_id, tab_id } => {
                    if let Some(ent) = weak.upgrade() {
                        let (nid, tid) = (node_id.clone(), tab_id.clone());
                        ent.update(cx, |this, cx| {
                            this.active_tabs.insert(nid, tid);
                            cx.notify();
                        });
                    }
                }
                ExtSurfaceEvent::DismissOverlay(_) => w.close_dialog(cx),
                _ => {}
            }
            if let Some(cb) = &outer {
                cb(ev, w, cx);
            }
        });
        let rctx = RenderCtx {
            on_event: Some(on_event),
            assets: Rc::clone(&self.assets),
            toggled_disclosures: self.toggled_disclosures.clone(),
            active_tabs: self.active_tabs.clone(),
        };
        div()
            .w_full()
            .child(render_surface(&self.frame.surface, &rctx, cx))
    }
}

pub(crate) fn open_surface_modal(
    frame: SurfaceFrame,
    resolved_assets: HashMap<String, PathBuf>,
    on_event: Option<ExtSurfaceActionFn>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExtSurfaceView> {
    let (title, width_rems) = match &frame.surface {
        ExtSurface::Dialog { title, width, .. } => (
            title.clone(),
            match width {
                DialogWidth::Narrow => 30.0,
                DialogWidth::Normal => 42.0,
                DialogWidth::Wide => 56.0,
            },
        ),
        ExtSurface::Wizard { title, .. } => (title.clone(), 48.0),
        ExtSurface::Sheet { title, .. } => (title.clone(), 44.0),
        ExtSurface::Page { title, .. } => (title.clone(), 58.0),
        ExtSurface::Widget { .. } | ExtSurface::Overlay { .. } => (String::new(), 38.0),
    };
    let view = cx.new(|_| ExtSurfaceView::new(frame, resolved_assets, on_event));
    let body = view.clone();
    open_modal_shell(
        ModalShellSpec {
            title: title.into(),
            width_rems,
            scroll: Some(("ext-surface-modal-scroll".into(), 36.0)),
            ..Default::default()
        },
        Rc::new(move |_, _| body.clone().into_any_element()),
        None,
        window,
        cx,
    );
    view
}

#[cfg(test)]
#[path = "surface_bridge_tests.rs"]
mod tests;
