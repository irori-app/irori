//! The two drop zones share the inspector's preflighted edits, undo and focus.
use super::*;
use crate::host::components::DraggedItem;
use gpui_kit::{Div, Stateful, StatefulInteractiveElement as _, WeakEntity, component::Icon};
use scenes::NavLink;

pub(super) fn destination(link: NavLink) -> (&'static str, I) {
    match link {
        NavLink::Library => ("shell.nav.library", I::LibraryBig),
        NavLink::Downloads => ("shell.nav.downloads", I::Download),
        NavLink::Stores => ("shell.nav.stores", I::Store),
        NavLink::Stats => ("shell.nav.stats", I::ChartColumn),
        NavLink::Settings => ("shell.nav.settings", I::Settings),
    }
}

pub(super) fn items(links: scenes::TitleLinks, top: bool) -> impl Iterator<Item = NavLink> {
    links.iter().filter(move |_| top).chain(
        NavLink::ALL
            .into_iter()
            .filter(move |&l| !top && !links.contains(l)),
    )
}

struct Drag {
    owner: WeakEntity<Sheet>,
    revision: u64,
    selected: String,
    link: NavLink,
    top: bool,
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
    let top = options[0].navigation.unwrap().0;
    let owner = view.clone();
    let id = if top {
        "studio-title-links"
    } else {
        "studio-sidebar-links"
    };
    let title = t(if top {
        "addons.studio.title_bar"
    } else {
        "settings.pair.sidebar"
    });
    let mut zone = h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .min_h(rems(2.6))
        .gap_1()
        .p_1()
        .flex_wrap()
        .when(!top, |el| el.flex_col().items_start())
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary.opacity(0.4));
    zone = target(zone, top, owner, busy);
    for (col, b) in options.iter().enumerate() {
        let Some((_, Some(link))) = b.navigation else {
            continue;
        };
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
            button = source(button, link, top, view, ws);
        }
        zone = zone
            .child(button.debug_selector(move || format!("studio-link-{}", destination(link).0)));
    }
    v_flex()
        .gap_1()
        .w_full()
        .child(muted(cx, title))
        .child(zone)
}

fn target(zone: Stateful<Div>, top: bool, owner: WeakEntity<Sheet>, busy: bool) -> Stateful<Div> {
    zone.drag_over::<Drag>(move |style, drag, _, cx| {
        if drag.top != top && !busy {
            style
                .bg(cx.theme().drop_target)
                .border_color(cx.theme().primary)
        } else {
            style
        }
    })
    .on_drop(move |drag: &Drag, w, cx| {
        if busy || drag.top == top || drag.owner.entity_id() != owner.entity_id() {
            return;
        }
        let Some(entity) = owner.upgrade() else {
            return;
        };
        entity.update(cx, |ed, cx| {
            let Some(s) = &ed.studio else { return };
            let ws = &s.work;
            if ed.busy || ws.revision != drag.revision || ws.selected != drag.selected {
                return;
            }
            if let Some(b) =
                ws.rows.iter().flatten().find(|b| {
                    b.navigation == Some((drag.top, Some(drag.link))) && b.error.is_none()
                })
            {
                ed.invoke(b.action.clone(), w, cx);
                cx.stop_propagation();
            }
        });
    })
}
fn source(
    button: Stateful<Div>,
    link: NavLink,
    top: bool,
    view: &WeakEntity<Sheet>,
    ws: &Workspace,
) -> Stateful<Div> {
    let drag = Drag {
        owner: view.clone(),
        revision: ws.revision,
        selected: ws.selected.clone(),
        link,
        top,
    };
    button.on_drag(drag, |d, _, _, cx| {
        cx.stop_propagation();
        cx.new(|_| DraggedItem::<Sheet>::new("nav", t(destination(d.link).0)))
    })
}

pub(super) fn sample(
    top: bool,
    links: scenes::TitleLinks,
    ws: &Workspace,
    cx: Option<&Context<Sheet>>,
    scale: f32,
    gap: f32,
    wide: bool,
) -> AnyElement {
    let mut bar = h_flex()
        .id(if top {
            "preview-title-links"
        } else {
            "preview-sidebar-links"
        })
        .debug_selector(move || {
            if top {
                "preview-title-links".into()
            } else {
                "preview-sidebar-links".into()
            }
        })
        .w_full()
        .min_w_0()
        .min_h(rems(2.25 * scale))
        .gap(rems(gap * scale))
        .when(!top && !wide, |el| el.flex_col().items_start())
        .when(top, |el| {
            el.justify_end().rounded_md().px_1().child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .child(t("addons.studio.title_bar")),
            )
        });
    if let Some(cx) = cx {
        bar = target(bar, top, cx.weak_entity(), false);
    }
    for link in items(links, top) {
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
            cell =
                source(cell, link, top, &cx.weak_entity(), ws).hover(move |style| style.bg(hover));
        }
        bar = bar.child(cell);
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
