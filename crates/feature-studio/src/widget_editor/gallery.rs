use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{EntityId, MouseButton};

#[derive(Clone)]
pub(super) struct Move {
    owner: EntityId,
    index: usize,
}
impl Move {
    pub(super) fn source(
        button: Stateful<Div>,
        index: usize,
        cx: &Context<Editor>,
    ) -> Stateful<Div> {
        let drag = Self {
            owner: cx.entity_id(),
            index,
        };
        button.on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
    }

    pub(super) fn target(
        button: Stateful<Div>,
        action: impl Fn() -> Edit + 'static,
        cx: &Context<Editor>,
    ) -> Stateful<Div> {
        button.on_drop(cx.listener(move |ed, drag: &Self, w, cx| {
            if drag.owner == cx.entity_id() && drag.index < ed.panel.tiles.len() {
                ed.selection = drag.index;
                ed.layer = 0;
                ed.edit(action(), w, cx);
                cx.stop_propagation();
            }
        }))
    }
}
impl Render for Move {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_2()
            .bg(cx.theme().secondary)
            .rounded_lg()
            .text_color(cx.theme().primary)
            .child(format!("#{}", self.index + 1))
    }
}
fn thumbnail(source: Source, i: usize, catalog: &Catalog, cx: &App) -> Div {
    let art = |index: usize| {
        if let Some(source) = catalog.art {
            img(source(
                crate::host::pack_theme::studio_art::sample(index % 3).image(true),
            ))
            .size_full()
            .object_fit(ObjectFit::Cover)
        } else {
            super::art(index)
        }
    };
    let accent = cx.theme().primary;
    let d = div()
        .w_full()
        .h(rems(2.65))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .overflow_hidden()
        .bg(accent.opacity(0.07));
    match source {
        Source::Picture | Source::Resume | Source::Pin | Source::Slideshow | Source::Selection => {
            d.child(art(i))
        }
        Source::Shelf | Source::Extension => d.gap_1().children((0..3).map(|i| {
            div()
                .flex_1()
                .h_full()
                .rounded_sm()
                .overflow_hidden()
                .child(art(i))
        })),
        Source::Activity => {
            d.gap_1()
                .items_end()
                .children([0.6, 1.2, 0.3, 1.8, 1.4, 2., 0.9].into_iter().map(|h| {
                    div()
                        .bg(accent.opacity(0.75))
                        .rounded_sm()
                        .w(rems(0.42))
                        .h(rems(h))
                }))
        }
        Source::Achievements | Source::Downloads => d.child(
            v_flex()
                .gap_1()
                .w(rems(4.))
                .items_center()
                .child(Icon::new(source.icon()).small().text_color(accent))
                .child(
                    div()
                        .w_full()
                        .h(rems(0.25))
                        .rounded_full()
                        .bg(accent.opacity(0.15))
                        .child(div().h_full().w(rems(2.6)).bg(accent)),
                ),
        ),
        _ => d
            .text_xl()
            .font_semibold()
            .text_color(accent)
            .child(Icon::new(source.icon()).text_color(accent)),
    }
}
impl Editor {
    pub(super) fn board(&self, cx: &Context<Self>) -> Div {
        let mut bar = row().child(label(format!(
            "{}  ·  {} / {}",
            t("ui.studio.widgets"),
            self.panel.tiles.len(),
            LIMIT
        )));
        if self.panel.tiles.is_empty() {
            return bar;
        }
        let mut list = row();
        for (i, tile) in self.panel.tiles.iter().enumerate() {
            let p = &tile.parts[0];
            let accent = cx.theme().primary;
            let item = button(
                format!("widget-select-{i}"),
                caption(p),
                i == self.selection,
                Edit::Select(i, 0),
                cx,
            )
            .flex_row_reverse()
            .gap_1()
            .child(Icon::new(IconName::GripVertical).small())
            .w(rems(7.8 + 2.2 * f32::from(tile.span)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .map(|item| Move::source(item, i, cx))
            .drag_over::<Move>(move |s, _, _, _| s.border_color(accent).bg(accent.opacity(0.25)))
            .map(|item| Move::target(item, move || TileEdit::Move(i).into(), cx));
            list = list.child(item);
        }
        bar = bar.child(list);
        bar
    }
    pub(super) fn gallery(&self, width: f32, cx: &Context<Self>) -> Div {
        let mut grid = row();
        let count = (width / 10.5).floor().clamp(2., 5.);
        let query = self.query.read(cx).value().trim().to_lowercase();
        let mut count_visible = 0;
        let mut categories = row();
        for (i, k) in [
            "library.chips.all",
            "library.collection.games_heading",
            "library.edit.tab.artwork",
            "game.info.details",
        ]
        .into_iter()
        .enumerate()
        {
            categories = categories.child(
                button(
                    format!("widget-category-{i}"),
                    t(k),
                    self.category == i as u8,
                    Edit::Category(i as u8),
                    cx,
                )
                .rounded_full(),
            );
        }
        for (i, s) in SOURCES.into_iter().enumerate() {
            if (self.category != 0 && category(s) != self.category)
                || !s.name().to_lowercase().contains(&query)
            {
                continue;
            }
            count_visible += 1;
            let mut button = button(
                format!("widget-add-{i}"),
                s.name(),
                false,
                TileEdit::Add(s),
                cx,
            )
            .flex_col_reverse()
            .py_2()
            .gap_2()
            .w(rems((width - 0.4) / count - 0.3));
            button = button.child(thumbnail(s, i, &self.catalog, cx));
            grid = grid.child(button);
        }
        let heading = if self.append {
            t("addons.widgets.combine")
        } else {
            t("addons.widgets.add")
        };
        let search = h_flex()
            .gap_2()
            .items_center()
            .child(label(heading))
            .child(div().flex_1())
            .child(
                Icon::new(IconName::Search)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .w(rems((width * 0.42).max(6.)))
                    .child(Input::new(&self.query)),
            );
        v_flex()
            .w_full()
            .gap_2()
            .child(search)
            .child(categories)
            .child(grid)
            .when(count_visible == 0, |d| {
                d.child(label(t("shell.palette.empty.title")))
            })
    }
}

fn category(source: Source) -> u8 {
    use Source::*;
    match source {
        Pin | Resume | Random | Shelf | Selection | Rediscover | Extension => 1,
        Picture | Media | Music | Slideshow | Text | Decor => 2,
        _ => 3,
    }
}
