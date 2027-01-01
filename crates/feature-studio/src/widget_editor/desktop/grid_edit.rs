use super::*;
use gallery::Move;
impl Editor {
    pub(in crate::widget_editor) fn layout_panel(&self, cx: &Context<Self>) -> Div {
        let p = &self.panel;
        let mut d = v_flex().w_full().gap_2().child(
            row()
                .child(button(
                    "grid-mode",
                    t("addons.scene.grid"),
                    p.desk.grid,
                    Edit::Set(Set::Grid),
                    cx,
                ))
                .child(button(
                    "grid-fill",
                    t("addons.label.fill"),
                    false,
                    Edit::Set(Set::Fill),
                    cx,
                ))
                .child(button(
                    "grid-direction",
                    if p.desk.vertical { "↕" } else { "↔" },
                    p.desk.vertical,
                    Edit::Set(Set::Vertical),
                    cx,
                )),
        );
        let Some(tile) = p.tiles.get(self.selection) else {
            return d.child(label(t("addons.widgets.hint")));
        };
        let l = &tile.layout;
        let active: Vec<_> = p
            .tiles
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.layout.zone == l.zone
                    && t.layout.page == l.page
                    && (t.layout.folder.is_empty() || t.layout.folder == l.folder)
            })
            .collect();
        let rects = grid::place(
            &active.iter().map(|(_, t)| (*t).clone()).collect::<Vec<_>>(),
            6,
        );
        let accent = cx.theme().primary;
        d = d.child(label(t("addons.widgets.place")));
        let rows = rects
            .iter()
            .map(|r| r.y + r.h)
            .max()
            .unwrap_or_default()
            .max(6);
        for y in 0..rows {
            let mut line = h_flex().gap_1().w_full();
            for x in 0..6 {
                let occupant = rects
                    .iter()
                    .position(|r| r.contains(x, y))
                    .and_then(|k| active.get(k).map(|(idx, _)| *idx));
                let name = occupant.map_or_else(
                    || {
                        if y < 6 {
                            "＋".to_string()
                        } else {
                            "·".to_string()
                        }
                    },
                    |i| {
                        p.tiles
                            .get(i)
                            .and_then(|t| t.parts.first())
                            .map_or_else(String::new, |part| caption(part).to_string())
                    },
                );
                let cell = (y * 6 + x) as u8;
                let op = match occupant {
                    Some(i) => Edit::Select(i, 0),
                    None if y < 6 => Edit::Set(Set::Place(cell)),
                    _ => Edit::Tool(Tool::Layout),
                };
                let b = button(
                    format!("grid-{cell}"),
                    name,
                    occupant == Some(self.selection),
                    op,
                    cx,
                )
                .h(rems(2.9))
                .when_some(occupant, |d, i| {
                    if let Some(icon) = p
                        .tiles
                        .get(i)
                        .and_then(|t| t.parts.first())
                        .map(|part| part.source.icon())
                    {
                        d.flex_col_reverse()
                            .gap_1()
                            .child(gpui_kit::component::Icon::new(icon))
                    } else {
                        d
                    }
                })
                .flex_1()
                .when_some(occupant, |b, i| {
                    b.on_drag(
                        Move {
                            owner: cx.entity_id(),
                            index: i,
                        },
                        |d, _, _, cx| cx.new(|_| d.clone()),
                    )
                })
                .when(y < 6, |b| {
                    b.drag_over::<Move>(move |d, _, _, _| d.bg(accent.opacity(0.4)))
                        .on_drop(cx.listener(move |ed, m: &Move, w, cx| {
                            if m.owner == cx.entity_id() && m.index < ed.panel.tiles.len() {
                                ed.selection = m.index;
                                ed.layer = 0;
                                ed.edit(Edit::Set(Set::Place(cell)), w, cx);
                                cx.stop_propagation();
                            }
                        }))
                });
                line = line.child(b);
            }
            d = d.child(line);
        }
        d
    }
    pub(in crate::widget_editor) fn position(&self, cx: &Context<Self>) -> Div {
        let mut d = v_flex().w_full().gap_2();
        let Some(tl) = self.panel.tiles.get(self.selection) else {
            return d;
        };
        let l = &tl.layout;
        let mut zones = row();
        for (zone, name) in [
            (Zone::Top, t("addons.widgets.top")),
            (Zone::Bottom, t("addons.widgets.bottom")),
            (Zone::Left, t("addons.widgets.left")),
            (Zone::Right, t("addons.widgets.right")),
            (Zone::Sidebar, t("library.look.focus_sidebar")),
            (Zone::Game, t("ui.logs.source.game")),
            (Zone::Banner, t("addons.studio.banner")),
            (Zone::Home, t("ui.studio.start")),
        ] {
            zones = zones.child(button(
                format!("zone-{zone:?}"),
                name,
                l.zone == zone,
                Edit::Set(Set::Layout(Layout { zone, ..l.clone() })),
                cx,
            ));
        }
        let mut width = row().child(label(t("settings.pair.width")));
        let mut height = row().child(label(t("addons.studio.height")));
        for n in 1..=3 {
            width = width.child(button(
                format!("w-{n}"),
                n.to_string(),
                tl.span == n,
                Edit::Span(n),
                cx,
            ));
            height = height.child(button(
                format!("h-{n}"),
                n.to_string(),
                l.height == n,
                Edit::Set(Set::Layout(Layout {
                    height: n,
                    ..l.clone()
                })),
                cx,
            ));
        }
        let mut pages = row().child(label(t("addons.widgets.page")));
        for page in 0..6 {
            pages = pages.child(button(
                format!("page-{page}"),
                (page + 1).to_string(),
                l.page == page,
                Edit::Set(Set::Layout(Layout { page, ..l.clone() })),
                cx,
            ));
        }
        d = d.child(
            row()
                .child(label(format!(
                    "#{} · {}",
                    self.selection + 1,
                    caption(&tl.parts[0])
                )))
                .child(button(
                    "lock",
                    if l.locked {
                        t("game.install.unlock")
                    } else {
                        t("addons.label.lock")
                    },
                    l.locked,
                    Edit::Set(Set::Lock),
                    cx,
                )),
        );
        if l.locked {
            return d.child(label(t("addons.widgets.lock")));
        }
        d.child(zones)
            .child(width)
            .child(height)
            .child(pages)
            .child(Input::new(&self.page))
            .child(label(t("settings.art.media.folder")))
            .child(Input::new(&self.folder))
    }
}
