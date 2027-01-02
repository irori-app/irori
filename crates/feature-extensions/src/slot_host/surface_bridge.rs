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
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Hsla, Img,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    rems,
};
use irori_core::{GameId, Runner};
use irori_extensions::ui_slot::surface::{
    BackgroundFit, BackgroundImage, BoxNode, DialogWidth, ExtSurface, LayoutAlign,
    LayoutBackground, LayoutDirection, LayoutJustify, LayoutStyle, SurfaceEffect, SurfaceFrame,
    SurfaceNode, SurfaceNodeKind as K, SurfaceTone, WizardStep,
};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{ModalShellSpec, PillTone, art_img, art_img_path, open_modal_shell};
use irori_ui::models;
use irori_ui::surface::hairline_color;

pub(crate) use controls::surface_icon_name;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ExtSurfaceEvent {
    Action(String, Option<SharedString>),
    Link(String),
    Toggle(String, Option<String>, bool),
    Number(String, Option<String>, f64),
    Select(String, Option<String>, String),
    TextEdit(String, Option<String>, String),
    Pick(String, String, bool, Option<String>),
    TabSelected(String, String),
    DisclosureToggled(String),
    GameSelected(String, String),
    ExternalSelected(String, String),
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
pub(super) fn icon_el(ic: IconName, small: bool, color: Hsla) -> Icon {
    let i = Icon::new(ic).flex_shrink_0().text_color(color);
    if small { i.small() } else { i.xsmall() }
}
pub(super) fn pill_chip(
    id: String,
    sel: bool,
    icon: Option<&str>,
    label: String,
    expand: bool,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    let (bc, bg, fg) = if sel {
        (t.primary.opacity(0.5), t.primary.opacity(0.16), t.primary)
    } else {
        (hairline_color(cx), t.transparent, t.muted_foreground)
    };
    h_flex()
        .id(slot_eid(id))
        .when(expand, |e| e.flex_1().w_0().min_w_0().justify_center())
        .px(rems(0.55))
        .py(rems(0.28))
        .rounded_full()
        .gap(rems(0.3))
        .items_center()
        .text_xs()
        .font_medium()
        .when(!expand, |e| e.border_1().border_color(bc))
        .bg(bg)
        .text_color(fg)
        .when_some(icon, |r, ic| {
            r.child(icon_el(surface_icon_name(ic), false, fg))
        })
        .child(label)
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
pub(super) fn tone_fg(tone: SurfaceTone, cx: &App) -> Hsla {
    if tone == SurfaceTone::Muted {
        cx.theme().muted_foreground
    } else {
        tone_pill(tone).accent(cx).unwrap_or(cx.theme().foreground)
    }
}

pub(super) fn resolve_game(
    key: &str,
    hero: bool,
    cx: &mut App,
) -> Option<(SharedString, Option<Img>)> {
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
    };
    let img = url.and_then(|u| art_img(u, if hero { 640 } else { 240 }, false, cx));
    Some((game.title.clone().into(), img))
}

pub(super) fn resolve_image(src: &str, rctx: &RenderCtx, cx: &mut App) -> Option<Img> {
    if let Some(k) = src.strip_prefix("game-art:") {
        return resolve_game(k, false, cx).and_then(|(_, img)| img);
    }
    if let Some(k) = src.strip_prefix("game-hero:") {
        return resolve_game(k, true, cx).and_then(|(_, img)| img);
    }
    if let Some(path) = rctx.assets.get(src) {
        return art_img_path(path, 360, true, cx);
    }
    src.starts_with("https://")
        .then(|| art_img(src, 360, true, cx))
        .flatten()
}

fn wrap_bg(inner: Div, bg: Option<&BackgroundImage>, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let Some((b, img)) = bg.and_then(|b| resolve_image(&b.src, rctx, cx).map(|i| (b, i))) else {
        return inner.into_any_element();
    };
    let fit = match b.fit {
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
                .opacity(b.opacity.clamp(0.0, 1.0))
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
        } => titled_surface(title, *max_width, true, body, rctx, cx),
        ExtSurface::Sheet { title, body } => titled_surface(title, None, false, body, rctx, cx),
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
                            .child(icon_el(IconName::X, true, theme.muted_foreground)),
                    ),
                )
            })
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
    }
}

fn titled_surface(
    title: &str,
    max_width: Option<u16>,
    large: bool,
    body: &[SurfaceNode],
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let hdr = if large {
        div().text_lg()
    } else {
        div().text_base()
    };
    vcol(0.75)
        .when_some(max_width, |c, mw| c.max_w(px(f32::from(mw))))
        .child(
            hdr.font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_owned()),
        )
        .children(render_nodes(body, rctx, cx))
        .into_any_element()
}

fn render_nodes(nodes: &[SurfaceNode], rctx: &RenderCtx, cx: &mut App) -> Vec<AnyElement> {
    nodes.iter().map(|n| render_node(n, rctx, cx)).collect()
}

fn render_layout(
    s: &LayoutStyle,
    bg: Option<&BackgroundImage>,
    children: &[SurfaceNode],
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let t = cx.theme();
    let mut el = if s.direction == LayoutDirection::Row {
        h_flex()
    } else {
        v_flex()
    }
    .w_full()
    .min_w_0()
    .gap(px(f32::from(s.gap)))
    .when(s.wrap, |e| e.flex_wrap())
    .when(s.padding > 0, |e| e.p(px(f32::from(s.padding))))
    .when(s.grow > 0, |e| e.flex_1())
    .when(s.border, |e| e.border_1().border_color(hairline_color(cx)))
    .when_some(s.max_width, |e, v| e.max_w(px(f32::from(v))))
    .when_some(s.min_height, |e, v| e.min_h(px(f32::from(v))))
    .when_some(s.basis, |e, v| e.w(px(f32::from(v))))
    .when_some(s.radius, |e, v| e.rounded(px(f32::from(v))));
    el = match s.align {
        LayoutAlign::Start => el.items_start(),
        LayoutAlign::Center => el.items_center(),
        LayoutAlign::End => el.items_end(),
        LayoutAlign::Stretch => el,
    };
    el = match s.justify {
        LayoutJustify::Start => el.justify_start(),
        LayoutJustify::Center => el.justify_center(),
        LayoutJustify::End => el.justify_end(),
        LayoutJustify::Between => el.justify_between(),
    };
    el = match s.background {
        LayoutBackground::Panel => el.bg(t.secondary.opacity(0.65)),
        LayoutBackground::Card => el.bg(t.secondary),
        LayoutBackground::Accent => el.bg(t.primary.opacity(0.12)),
        LayoutBackground::None => el,
    };
    let items = render_nodes(children, rctx, cx);
    el = match s.min_item_width {
        Some(w) => el.children(
            items
                .into_iter()
                .map(|c| div().flex_1().min_w(px(f32::from(w))).child(c)),
        ),
        None => el.children(items),
    };
    wrap_bg(el, bg, rctx, cx)
}

fn render_box(b: &BoxNode, horiz: bool, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    (if horiz { h_flex() } else { v_flex() })
        .w_full()
        .min_w_0()
        .gap(px(f32::from(b.gap.pixels())))
        .when(horiz && b.wrap, |r| r.flex_wrap())
        .children(render_nodes(&b.children, rctx, cx))
        .into_any_element()
}

fn render_node(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match &node.kind {
        K::Layout {
            style,
            background_image,
            children,
        } => render_layout(style, background_image.as_ref(), children, rctx, cx),
        K::Stack(b) => render_box(b, false, rctx, cx),
        K::Row(b) => render_box(b, true, rctx, cx),
        K::Disclosure(d) => {
            let is_open = d.open ^ rctx.toggled_disclosures.contains(&node.id);
            let chev = if is_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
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
                            ExtSurfaceEvent::DisclosureToggled(node.id.clone()),
                        ))
                        .child(txt_sm(d.title.clone(), theme.foreground, true))
                        .child(icon_el(chev, false, theme.muted_foreground)),
                )
                .when(is_open, |c| {
                    c.child(
                        vcol(0.45)
                            .px(rems(0.65))
                            .pb(rems(0.6))
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .children(render_nodes(&d.children, rctx, cx)),
                    )
                })
                .into_any_element()
        }
        K::Section(s) => vcol(0.4)
            .child(heading_xs(s.title.clone(), cx))
            .when_some(s.description.clone(), |c, d| c.child(muted_xs(d, cx)))
            .children(render_nodes(&s.children, rctx, cx))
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
        K::Tabs { active, tabs } => {
            let cur = rctx
                .active_tabs
                .get(&node.id)
                .map(String::as_str)
                .or(active.as_deref())
                .or_else(|| tabs.first().map(|t| t.id.as_str()));
            let bar = hrow(0.25).flex_wrap().children(tabs.iter().map(|t| {
                pill_chip(
                    format!("tab-{}-{}", node.id, t.id),
                    cur == Some(t.id.as_str()),
                    t.icon.as_deref(),
                    t.label.clone(),
                    false,
                    cx,
                )
                .cursor_pointer()
                .on_click(on_emit(
                    rctx,
                    ExtSurfaceEvent::TabSelected(node.id.clone(), t.id.clone()),
                ))
            }));
            let body = tabs
                .iter()
                .find(|t| cur == Some(t.id.as_str()))
                .or_else(|| tabs.first())
                .map(|t| render_nodes(&t.body, rctx, cx))
                .unwrap_or_default();
            vcol(0.5).child(bar).children(body).into_any_element()
        }
        _ => leaves::render_leaf(node, rctx, cx),
    }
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
        assets: HashMap<String, PathBuf>,
        on_event: Option<ExtSurfaceActionFn>,
    ) -> Self {
        Self {
            frame,
            assets: Rc::new(assets),
            toggled_disclosures: BTreeSet::new(),
            active_tabs: BTreeMap::new(),
            on_event,
        }
    }
}

impl Render for ExtSurfaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (weak, outer) = (cx.entity().downgrade(), self.on_event.clone());
        let on_event: ExtSurfaceActionFn = Rc::new(move |ev, w, cx| {
            if let Some(ent) = weak.upgrade() {
                match &ev {
                    ExtSurfaceEvent::DisclosureToggled(nid) => {
                        let nid = nid.clone();
                        ent.update(cx, |this, cx| {
                            if !this.toggled_disclosures.remove(&nid) {
                                this.toggled_disclosures.insert(nid);
                            }
                            cx.notify();
                        });
                    }
                    ExtSurfaceEvent::TabSelected(nid, tid) => {
                        let (nid, tid) = (nid.clone(), tid.clone());
                        ent.update(cx, |this, cx| {
                            this.active_tabs.insert(nid, tid);
                            cx.notify();
                        });
                    }
                    ExtSurfaceEvent::DismissOverlay(_) => w.close_dialog(cx),
                    _ => {}
                }
            } else if matches!(ev, ExtSurfaceEvent::DismissOverlay(_)) {
                w.close_dialog(cx);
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
) {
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
    let mut close = false;
    for eff in &frame.effects {
        match eff {
            SurfaceEffect::Toast { message, .. } => {
                irori_ui::toast::notify_info(message.clone(), window, cx)
            }
            SurfaceEffect::Close => close = true,
            _ => {}
        }
    }
    if close {
        window.close_dialog(cx);
        return;
    }
    let view = cx.new(|_| ExtSurfaceView::new(frame, resolved_assets, on_event));
    open_modal_shell(
        ModalShellSpec {
            title: title.into(),
            width_rems,
            scroll: Some(("ext-surface-modal-scroll".into(), 36.0)),
            ..Default::default()
        },
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

#[cfg(test)]
#[path = "surface_bridge_tests.rs"]
mod tests;
