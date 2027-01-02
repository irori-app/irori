use super::*;
use gallery::Move;
impl Editor {
    pub(in crate::widget_editor) fn layout_panel(&self, cx: &Context<Self>) -> Div {
        let p = &self.panel;
        let direction = if p.desk.vertical { "↕" } else { "↔" };
        let controls = toolbar!(button, row(), cx;
            "grid-mode" => t("addons.scene.grid"), Edit::Set(Set::Grid), p.desk.grid;
            "grid-fill" => t("addons.label.fill"), Edit::Set(Set::Fill);
            "grid-direction" => direction, Edit::Set(Set::Vertical), p.desk.vertical;
        );
        let mut d = v_flex().w_full().gap_2().child(controls);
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
                let part = occupant.and_then(|i| p.tiles.get(i)?.parts.first());
                let name = match (occupant, part) {
                    (_, Some(part)) => caption(part).to_string(),
                    (Some(_), None) => String::new(),
                    (None, _) if y < 6 => "＋".into(),
                    _ => "·".into(),
                };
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
                .when_some(part, |d, part| {
                    d.flex_col_reverse()
                        .gap_1()
                        .child(gpui_kit::component::Icon::new(part.source.icon()))
                })
                .flex_1()
                .when_some(occupant, |b, i| Move::source(b, i, cx))
                .when(y < 6, |b| {
                    let zone = b.drag_over::<Move>(move |d, _, _, _| d.bg(accent.opacity(0.4)));
                    Move::target(zone, move || Edit::Set(Set::Place(cell)), cx)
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
        let layout = |l| Edit::Set(Set::Layout(l));
        let zones = choice_row(
            row(),
            "zone",
            l.zone,
            [
                (Zone::Top, t("addons.widgets.top")),
                (Zone::Bottom, t("addons.widgets.bottom")),
                (Zone::Left, t("addons.widgets.left")),
                (Zone::Right, t("addons.widgets.right")),
                (Zone::Sidebar, t("library.look.focus_sidebar")),
                (Zone::Game, t("ui.logs.source.game")),
                (Zone::Banner, t("addons.studio.banner")),
                (Zone::Home, t("ui.studio.start")),
            ],
            |zone| layout(Layout { zone, ..l.clone() }),
            cx,
        );
        let labeled = |key| row().child(label(t(key)));
        let width = three_sizes(
            labeled("settings.pair.width"),
            "w",
            tl.span,
            TileEdit::Span,
            cx,
        );
        let height = three_sizes(
            labeled("addons.studio.height"),
            "h",
            l.height,
            |height| {
                layout(Layout {
                    height,
                    ..l.clone()
                })
            },
            cx,
        );
        let pages = choice_row(
            labeled("addons.widgets.page"),
            "page",
            l.page,
            (0..6).map(|page| (page, (page + 1).to_string().into())),
            |page| layout(Layout { page, ..l.clone() }),
            cx,
        );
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
