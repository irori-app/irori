//! Both views use the same drop targets and one undoable edit per move.
use super::*;
use crate::host::components::DraggedItem;
use gpui_kit::{Div, Stateful, StatefulInteractiveElement as _, WeakEntity, component::Icon};
pub(super) use irori_ui_widgets::navigation_link as destination;
use scenes::{NavLink, TitleLinks, TitleZone as Zone};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Control {
    pub top: bool,
    pub link: Option<NavLink>,
    pub links: TitleLinks,
}

fn position(links: TitleLinks, link: NavLink) -> Option<Zone> {
    links
        .zone(link)
        .or((link == NavLink::Search).then_some(Zone::Center))
}
fn group(links: TitleLinks, zone: Zone) -> impl Iterator<Item = NavLink> {
    (zone == Zone::Center && !links.contains(NavLink::Search))
        .then_some(NavLink::Search)
        .into_iter()
        .chain(links.in_zone(zone))
}
pub(super) fn items(links: TitleLinks, top: bool) -> impl Iterator<Item = NavLink> {
    Zone::ALL
        .into_iter()
        .filter(move |_| top)
        .flat_map(move |z| group(links, z))
        .chain(
            NavLink::ALL
                .into_iter()
                .filter(move |&l| !top && !links.contains(l)),
        )
}

/// Keyboard and controller activation visit all available regions.
pub(super) fn cycle(links: TitleLinks, link: NavLink) -> TitleLinks {
    let target = match position(links, link) {
        None => Some(Zone::Right),
        Some(Zone::Right) => Some(Zone::Left),
        Some(Zone::Left) => Some(Zone::Center),
        Some(Zone::Center) if link == NavLink::Search => Some(Zone::Right),
        Some(Zone::Center) => None,
    };
    links.place(link, target, None)
}

fn caption(zone: Zone) -> SharedString {
    t(match zone {
        Zone::Left => "addons.widgets.left",
        Zone::Center => "addons.studio.center",
        Zone::Right => "addons.widgets.right",
    })
}

struct Drag {
    owner: WeakEntity<Sheet>,
    revision: u64,
    selected: String,
    link: NavLink,
    zone: Option<Zone>,
}

fn moved(
    links: TitleLinks,
    link: NavLink,
    zone: Option<Zone>,
    before: Option<NavLink>,
) -> TitleLinks {
    let mut links = links;
    if before == Some(NavLink::Search) && !links.contains(NavLink::Search) {
        links = links.place(
            NavLink::Search,
            Some(Zone::Center),
            links.in_zone(Zone::Center).next(),
        );
    }
    links.place(link, zone, before)
}

fn target(
    el: Stateful<Div>,
    zone: Option<Zone>,
    before: Option<NavLink>,
    owner: WeakEntity<Sheet>,
) -> Stateful<Div> {
    let accepts = move |d: &Drag| {
        before != Some(d.link)
            && (zone.is_some() || (d.zone.is_some() && d.link != NavLink::Search))
    };
    el.drag_over::<Drag>(move |style, d, _, cx| {
        if accepts(d) {
            style
                .bg(cx.theme().drop_target)
                .border_color(cx.theme().primary)
        } else {
            style
        }
    })
    .on_drop(move |d: &Drag, w, cx| {
        if d.owner.entity_id() != owner.entity_id() {
            return;
        }
        cx.stop_propagation();
        if !accepts(d) {
            return;
        }
        let Some(entity) = owner.upgrade() else {
            return;
        };
        entity.update(cx, |ed, cx| {
            let Some(s) = &ed.studio else { return };
            let ws = &s.work;
            if ed.busy
                || ws.revision != d.revision
                || ws.selected != d.selected
                || !ws.edit_links(&d.selected)
            {
                return;
            }
            let Some((links, mut edit)) = ws.rows.iter().flatten().find_map(|b| {
                let c = b.navigation?;
                let Action::Change(edit) = &b.action else {
                    return None;
                };
                (c.link == Some(d.link) && b.error.is_none() && position(c.links, d.link) == d.zone)
                    .then(|| (c.links, edit.clone()))
            }) else {
                return;
            };
            let next = moved(links, d.link, zone, before);
            if next == links {
                return;
            }
            let (Edit::Appearance { style, .. } | Edit::Variant { style, .. }) = &mut edit else {
                return;
            };
            style.title_links =
                (ws.variant.is_some() || next != TitleLinks::default()).then_some(next);
            ed.invoke(Action::Change(edit), w, cx);
        });
    })
}

fn source(
    button: Stateful<Div>,
    link: NavLink,
    zone: Option<Zone>,
    view: &WeakEntity<Sheet>,
    ws: &Workspace,
) -> Stateful<Div> {
    let drag = Drag {
        owner: view.clone(),
        revision: ws.revision,
        selected: ws.selected.clone(),
        link,
        zone,
    };
    let button = button.on_drag(drag, |d, _, _, cx| {
        cx.stop_propagation();
        cx.new(|_| DraggedItem::<Sheet>::new("nav", t(destination(d.link).0)))
    });
    if zone.is_some() {
        target(button, zone, Some(link), view.clone())
    } else {
        button
    }
}

fn slots(top: bool) -> impl Iterator<Item = Option<Zone>> {
    Zone::ALL
        .into_iter()
        .filter(move |_| top)
        .map(Some)
        .chain((!top).then_some(None))
}

pub(super) fn line(
    row: usize,
    options: &[OptionButton],
    cursor: Option<usize>,
    busy: bool,
    view: &WeakEntity<Sheet>,
    ws: &Workspace,
    cx: &App,
) -> Div {
    let Some(Control { top, links, .. }) = options.first().and_then(|b| b.navigation) else {
        return div();
    };
    let mut zones = h_flex().w_full().gap_1().items_stretch();
    for zone in slots(top) {
        let id = match zone {
            None => "studio-sidebar-links",
            Some(Zone::Left) => "studio-title-left",
            Some(Zone::Center) => "studio-title-links",
            Some(Zone::Right) => "studio-title-right",
        };
        let mut panel = h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .flex_1()
            .min_w_0()
            .min_h(rems(2.6))
            .gap_1()
            .p_1()
            .flex_wrap()
            .when_else(
                top,
                |el| el.justify_center(),
                |el| el.flex_col().items_start(),
            )
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.4));
        if !busy {
            panel = target(panel, zone, None, view.clone());
        }
        if let Some(z) = zone {
            panel = panel.child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(caption(z)),
            );
        }
        for (col, b) in options.iter().enumerate() {
            let Some(link) = b.navigation.and_then(|c| c.link) else {
                continue;
            };
            if position(links, link) != zone {
                continue;
            }
            let cell = h_flex()
                .h(rems(2.))
                .gap_2()
                .rounded_full()
                .border_1()
                .border_color(if cursor == Some(col) {
                    cx.theme().ring
                } else {
                    gpui_kit::transparent_black()
                })
                .when_else(
                    top,
                    |el| el.w(rems(2.)).justify_center(),
                    |el| el.w_full().px_2(),
                )
                .child(Icon::new(destination(link).1).size(rems(1.12)))
                .when(!top, |el| {
                    el.child(div().min_w_0().truncate().text_sm().child(b.label.clone()))
                });
            let mut button = chrome::bind(cell, (row, col), b, busy, view, cx);
            if !busy && b.error.is_none() {
                button = source(button, link, zone, view, ws);
            }
            panel = panel.child(
                button.debug_selector(move || format!("studio-link-{}", destination(link).0)),
            );
        }
        zones = zones.child(panel);
    }
    let title = t(if top {
        "addons.studio.title_bar"
    } else {
        "settings.pair.sidebar"
    });
    v_flex()
        .gap_1()
        .w_full()
        .child(muted(cx, title))
        .child(zones)
}

pub(super) fn sample(
    top: bool,
    links: TitleLinks,
    ws: &Workspace,
    cx: Option<&Context<Sheet>>,
    scale: f32,
    gap: f32,
    wide: bool,
) -> AnyElement {
    let mut bar = h_flex().w_full().min_w_0().gap_1();
    for zone in slots(top) {
        let id = match zone {
            None => "preview-sidebar-links",
            Some(Zone::Left) => "preview-title-left",
            Some(Zone::Center) => "preview-title-links",
            Some(Zone::Right) => "preview-title-right",
        };
        let mut panel = h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .min_w_0()
            .flex_1()
            .min_h(rems(2.25 * scale))
            .gap(rems(gap * scale))
            .when(!top && !wide, |el| el.flex_col().items_start())
            .when(top, |el| el.flex_wrap().rounded_md().px_1())
            .when(zone == Some(Zone::Center), |el| el.justify_center())
            .when(zone == Some(Zone::Right), |el| el.justify_end());
        if let Some(cx) = cx {
            panel = target(panel, zone, None, cx.weak_entity());
            if top {
                panel = panel.bg(cx.theme().secondary.opacity(0.4));
            }
        }
        if let Some(z) = zone
            && cx.is_some()
            && group(links, z).next().is_none()
        {
            panel = panel.child(div().truncate().text_xs().child(caption(z)));
        }
        for link in items(links, top).filter(|&l| position(links, l) == zone) {
            let (key, icon) = destination(link);
            let mut cell = h_flex()
                .id(ElementId::Name(format!("preview-{key}").into()))
                .debug_selector(move || format!("studio-rail-{key}"))
                .rounded_full()
                .h(rems(2. * scale))
                .min_w_0()
                .gap_1()
                .when_else(
                    top,
                    |el| el.w(rems(2. * scale)).justify_center(),
                    |el| el.when(!wide, |el| el.w_full()),
                )
                .child(Icon::new(icon).size(rems(1.12 * scale)))
                .when(!top, |el| {
                    el.child(div().min_w_0().truncate().child(t(key)))
                });
            if let Some(cx) = cx {
                let hover = cx.theme().primary.opacity(0.12);
                cell = source(cell, link, zone, &cx.weak_entity(), ws)
                    .hover(move |style| style.bg(hover));
            }
            panel = panel.child(cell);
        }
        bar = bar.child(panel);
    }
    bar.into_any_element()
}
impl Workspace {
    pub(super) fn edit_links(&self, id: &str) -> bool {
        self.selected == id && self.pane == Pane::Design && !self.original && !self.locked(id)
    }
}

pub(super) fn title(
    plan: &geometry::Plan<'_>,
    ws: &Workspace,
    scale: f32,
    cx: Option<&Context<Sheet>>,
) -> Option<AnyElement> {
    if ws.surface?.id != "desktop.navigation" {
        return None;
    }
    let node = plan.nodes.iter().find(|p| p.kind == Kind::Links)?;
    Some(sample(
        true,
        node.style.title_links.unwrap_or_default(),
        ws,
        cx.filter(|_| ws.edit_links(node.id)),
        scale,
        0.25,
        false,
    ))
}
