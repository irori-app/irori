//! Direct zero-copy GPUI renderer, modal host, and all-14-effects executor for
//! unified declarative extension surfaces (`page`, `widget`, `dialog`, `wizard`,
//! `sheet`, `overlay`).

#[path = "surface_render.rs"]
mod render;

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
use irori_core::{GameId, Runner, cmd_spec::CancellationToken};
use irori_extensions::ui_slot::surface::{
    BackgroundFit, BackgroundImage, BoxNode, DialogWidth, ExtSurface, LayoutAlign,
    LayoutBackground, LayoutDirection, LayoutJustify, LayoutStyle, SurfaceEffect, SurfaceFrame,
    SurfaceNode, SurfaceNodeKind as K, SurfaceTone, parse_surface_frame,
};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{ModalShellSpec, PillTone, art_img, art_img_path, open_modal_shell};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models, run, toast};
use serde_json::{Value, json};

pub(crate) use render::surface_icon_name;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ExtSurfaceEvent {
    Action(String, Option<SharedString>),
    Link(String),
    Field(String, Option<String>, Value),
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

fn render_surface(surface: &ExtSurface, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match surface {
        ExtSurface::Page {
            title,
            max_width,
            body,
        } => vcol(0.75)
            .when_some(*max_width, |c, mw| c.max_w(px(f32::from(mw))))
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(title.clone()),
            )
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
        ExtSurface::Sheet { title, body } => vcol(0.75)
            .child(heading_xs(title.clone(), cx))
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
            let step = steps.get(*current_step).or_else(|| steps.first());
            let dots = h_flex()
                .gap(rems(0.3))
                .items_center()
                .children((0..steps.len()).map(|i| {
                    let w = if i == *current_step { 1.4 } else { 0.45 };
                    let bg = if i <= *current_step {
                        theme.primary
                    } else {
                        theme.muted
                    };
                    div().h(rems(0.35)).w(rems(w)).rounded_full().bg(bg)
                }));
            let title = step.map_or_else(SharedString::default, |s| s.title.clone().into());
            vcol(0.75)
                .child(row_between().child(heading_xs(title, cx)).child(dots))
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
                let btn = div()
                    .id("ext-overlay-dismiss")
                    .cursor_pointer()
                    .p(rems(0.25))
                    .rounded_full()
                    .hover(|s| s.bg(theme.muted.opacity(0.4)))
                    .on_click(on_emit(
                        rctx,
                        ExtSurfaceEvent::DismissOverlay(on_dismiss.clone()),
                    ))
                    .child(icon_el(IconName::X, true, theme.muted_foreground));
                r.child(h_flex().w_full().justify_end().child(btn))
            })
            .children(render_nodes(body, rctx, cx))
            .into_any_element(),
    }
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
        LayoutBackground::None => el,
        LayoutBackground::Panel => el.bg(t.muted.opacity(0.35)),
        LayoutBackground::Card => el.bg(t.secondary.opacity(0.8)),
        LayoutBackground::Accent => el.bg(t.primary.opacity(0.14)),
    };
    let rendered = render_nodes(children, rctx, cx);
    let el = match s.min_item_width {
        Some(mw) => el.children(
            rendered
                .into_iter()
                .map(|c| div().flex_1().min_w(px(f32::from(mw))).child(c)),
        ),
        None => el.children(rendered),
    };
    wrap_bg(el, bg, rctx, cx)
}

fn render_node(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let t = cx.theme();
    match &node.kind {
        K::Layout {
            style,
            background_image,
            children,
        } => render_layout(style, background_image.as_ref(), children, rctx, cx),
        K::Stack(BoxNode {
            gap,
            wrap,
            children,
        })
        | K::Row(BoxNode {
            gap,
            wrap,
            children,
        }) => {
            let direction = if matches!(node.kind, K::Row(_)) {
                LayoutDirection::Row
            } else {
                LayoutDirection::Column
            };
            render_layout(
                &LayoutStyle {
                    direction,
                    gap: gap.pixels(),
                    wrap: *wrap,
                    ..Default::default()
                },
                None,
                children,
                rctx,
                cx,
            )
        }
        K::Section(s) => vcol(0.45)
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
                .map_or_else(|| hairline_color(cx), |c| c.opacity(0.45));
            let card = vcol(0.55)
                .p(rems(0.75))
                .rounded(rems(0.65))
                .border_1()
                .border_color(border)
                .bg(t.secondary.opacity(0.72))
                .when_some(title.clone(), |c, ttl| c.child(heading_xs(ttl, cx)))
                .children(render_nodes(children, rctx, cx));
            wrap_bg(card, background_image.as_ref(), rctx, cx)
        }
        K::Disclosure(d) => {
            let open = d.open ^ rctx.toggled_disclosures.contains(&node.id);
            let hdr = hrow(0.4)
                .id(slot_eid(format!("disc-{}", node.id)))
                .cursor_pointer()
                .items_center()
                .on_click(on_emit(
                    rctx,
                    ExtSurfaceEvent::DisclosureToggled(node.id.clone()),
                ))
                .child(icon_el(
                    if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    false,
                    t.muted_foreground,
                ))
                .child(txt_sm(d.title.clone(), t.foreground, true));
            vcol(0.35)
                .child(hdr)
                .when(open, |c| {
                    c.child(
                        vcol(0.45)
                            .pl(rems(1.0))
                            .children(render_nodes(&d.children, rctx, cx)),
                    )
                })
                .into_any_element()
        }
        K::Tabs { active, tabs } => {
            let cur = rctx
                .active_tabs
                .get(&node.id)
                .or(active.as_ref())
                .map(String::as_str)
                .or_else(|| tabs.first().map(|t| t.id.as_str()));
            let bar = hrow(0.3).flex_wrap().children(tabs.iter().map(|tab| {
                pill_chip(
                    format!("tab-{}-{}", node.id, tab.id),
                    cur == Some(tab.id.as_str()),
                    tab.icon.as_deref(),
                    tab.label.clone(),
                    false,
                    cx,
                )
                .cursor_pointer()
                .on_click(on_emit(
                    rctx,
                    ExtSurfaceEvent::TabSelected(node.id.clone(), tab.id.clone()),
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
        _ => render::render_leaf(node, rctx, cx),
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

fn spawn_followup<T: Send + 'static>(
    ext_id: String,
    surface_id: String,
    task: irori_ui::BackendTask<anyhow::Result<T>>,
    to_event: impl FnOnce(T) -> Value + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    crate::view::actions::complete_window(window, cx, task, move |res, w, cx| {
        if let Ok(val) = res {
            spawn_surface_turn(ext_id, surface_id, to_event(val), false, w, cx);
        }
    });
}

pub(super) fn spawn_surface_turn(
    ext_id: String,
    surface_id: String,
    payload: Value,
    gesture: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let (host, eid, sid) = (
        backend(cx).ext_host.clone(),
        ext_id.clone(),
        surface_id.clone(),
    );
    let task = run(cx, async move {
        let (key, tok) = (
            irori_extensions::WorkerKey::default_slot(&eid),
            CancellationToken::new(),
        );
        let raw = if gesture {
            host.invoke_hook_with_gesture(&key, "ui.surface", payload, None, Some(5_000), tok)
                .await?
        } else {
            host.invoke_hook_for_slot(&key, "ui.surface", payload, None, Some(5_000), tok)
                .await?
        };
        let hosts = host
            .registered_manifest(&key)
            .map(|m| m.permissions.hosts)
            .unwrap_or_default();
        parse_surface_frame(&eid, &sid, raw, &hosts)
    });
    crate::view::actions::complete_window(window, cx, task, move |res, w, cx| {
        if let Ok(frame) = res {
            open_surface_modal_for(&ext_id, &surface_id, frame, HashMap::new(), None, w, cx);
        }
    });
}

fn spawn_effect_op(
    ext_id: String,
    surface_id: String,
    method: &'static str,
    params: Value,
    cb_action: String,
    w: &mut Window,
    cx: &mut App,
) {
    let (host, eid, sid) = (
        backend(cx).ext_host.clone(),
        ext_id.clone(),
        surface_id.clone(),
    );
    let task = run(cx, async move {
        Ok(irori_extensions::ui_slot_runner::invoke_host_op(&host, &eid, method, params).await)
    });
    spawn_followup(
        ext_id,
        surface_id,
        task,
        move |res| match res {
            Ok(data) => {
                json!({ "phase": "update", "surface": sid, "action": cb_action, "result": data })
            }
            Err(err) => {
                json!({ "phase": "update", "surface": sid, "action": cb_action, "error": format!("{err:#}") })
            }
        },
        w,
        cx,
    );
}

fn effect_host_op(eff: &SurfaceEffect) -> Option<(&'static str, Value, String)> {
    match eff {
        SurfaceEffect::PickFolder { pick_id, on_result } => Some((
            "host.files.pick",
            json!({ "id": pick_id }),
            on_result.clone(),
        )),
        SurfaceEffect::PickFile {
            pick_id,
            filters,
            on_result,
        } => Some((
            "host.files.pick",
            json!({ "id": pick_id, "filters": filters }),
            on_result.clone(),
        )),
        SurfaceEffect::Http(h) => Some((
            if h.local {
                "host.http.local"
            } else {
                "host.http.fetch"
            },
            json!({ "method": h.method, "url": h.url, "headers": h.headers, "body": h.body, "redirect": h.redirect }),
            h.request_id.clone(),
        )),
        SurfaceEffect::AuthWebSignIn {
            login_id,
            on_complete,
        } => Some((
            "host.auth.web_login",
            json!({ "id": login_id }),
            on_complete.clone(),
        )),
        SurfaceEffect::MoveDir(m) => Some((
            "host.files.move_dir",
            json!({ "src_handle": m.src_handle, "src_rel": m.src_rel, "dest_handle": m.dest_handle, "dest_name": m.dest_name }),
            m.on_done.clone(),
        )),
        _ => None,
    }
}

/// Execute all 14 validated [`SurfaceEffect`] variants off the GPUI UI thread.
pub(crate) fn execute_surface_effects(
    ext_id: &str,
    surface_id: &str,
    effects: &[SurfaceEffect],
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let mut should_close = false;
    for eff in effects {
        if let Some((method, params, cb)) = effect_host_op(eff) {
            spawn_effect_op(
                ext_id.to_owned(),
                surface_id.to_owned(),
                method,
                params,
                cb,
                window,
                cx,
            );
            continue;
        }
        match eff {
            SurfaceEffect::Toast { message, tone } => match tone {
                SurfaceTone::Success => toast::notify_success(message.clone(), window, cx),
                SurfaceTone::Warning => toast::notify_warning(message.clone(), window, cx),
                SurfaceTone::Danger => {
                    toast::notify_error(message.clone(), &anyhow::anyhow!("{message}"), window, cx)
                }
                _ => toast::notify_info(message.clone(), window, cx),
            },
            SurfaceEffect::Close => should_close = true,
            SurfaceEffect::Navigate { route } => super::desk_policy::navigate_route(route, cx),
            SurfaceEffect::OpenMetadataEditor { game_key } => {
                super::quick_dialogs::run_game_cb(game_key, "metadata", window, cx)
            }
            SurfaceEffect::OpenCovers { game_key } => {
                super::quick_dialogs::run_game_cb(game_key, "covers", window, cx)
            }
            SurfaceEffect::OpenGameSettings { game_key } => {
                super::quick_dialogs::run_game_cb(game_key, "settings", window, cx)
            }
            SurfaceEffect::OpenSurface { surface, args } => {
                spawn_surface_turn(
                    ext_id.to_owned(),
                    surface.clone(),
                    json!({ "phase": "open", "surface": surface, "args": args }),
                    true,
                    window,
                    cx,
                );
            }
            SurfaceEffect::Schedule { delay_ms, action } => {
                let (ms, act) = (*delay_ms, action.clone());
                let task = run(cx, async move {
                    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                    Ok(())
                });
                spawn_followup(
                    ext_id.to_owned(),
                    surface_id.to_owned(),
                    task,
                    move |()| json!({ "phase": "update", "action": act }),
                    window,
                    cx,
                );
            }
            SurfaceEffect::StartJob {
                job_id,
                handler,
                args,
            } => {
                let (host, eid, jid, hnd, a) = (
                    backend(cx).ext_host.clone(),
                    ext_id.to_owned(),
                    job_id.clone(),
                    handler.clone(),
                    args.clone(),
                );
                let task = run(cx, async move {
                    let key = irori_extensions::WorkerKey::default_slot(&eid);
                    Ok(host
                        .invoke_hook_for_slot(
                            &key,
                            &hnd,
                            a,
                            None,
                            Some(30_000),
                            CancellationToken::new(),
                        )
                        .await)
                });
                spawn_followup(
                    ext_id.to_owned(),
                    surface_id.to_owned(),
                    task,
                    move |res| json!({ "phase": "update", "jobId": jid, "ok": res.is_ok(), "result": res.ok() }),
                    window,
                    cx,
                );
            }
            _ => {}
        }
    }
    should_close
}

pub(crate) fn open_surface_modal_for(
    ext_id: &str,
    surface_id: &str,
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
    if execute_surface_effects(ext_id, surface_id, &frame.effects, window, cx) {
        window.close_dialog(cx);
        return;
    }
    let (eid, sid) = (ext_id.to_owned(), surface_id.to_owned());
    let default_ev: ExtSurfaceActionFn = on_event.unwrap_or_else(|| {
        Rc::new(move |ev, w, cx| match ev {
            ExtSurfaceEvent::Link(url) => cx.open_url(&url),
            ExtSurfaceEvent::Action(a, _) => spawn_surface_turn(
                eid.clone(),
                sid.clone(),
                json!({ "phase": "update", "action": a }),
                true,
                w,
                cx,
            ),
            ExtSurfaceEvent::Field(n, Some(a), v) => spawn_surface_turn(
                eid.clone(),
                sid.clone(),
                json!({ "phase": "update", "action": a, "field": n, "value": v }),
                true,
                w,
                cx,
            ),
            ExtSurfaceEvent::Pick(n, pid, _, on_p) => spawn_effect_op(
                eid.clone(),
                sid.clone(),
                "host.files.pick",
                json!({ "id": pid }),
                on_p.unwrap_or(n),
                w,
                cx,
            ),
            ExtSurfaceEvent::GameSelected(a, k) | ExtSurfaceEvent::ExternalSelected(a, k) => {
                spawn_surface_turn(
                    eid.clone(),
                    sid.clone(),
                    json!({ "phase": "update", "action": a, "selected": k }),
                    true,
                    w,
                    cx,
                )
            }
            _ => {}
        })
    });
    let view = cx.new(|_| ExtSurfaceView::new(frame, resolved_assets, Some(default_ev)));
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
