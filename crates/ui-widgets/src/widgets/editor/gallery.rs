use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{EntityId, MouseButton};

#[derive(Clone)]
pub(super) struct Move {
    pub(super) owner: EntityId,
    pub(super) index: usize,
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
fn thumbnail(source: Source, i: usize, cx: &App) -> Div {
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
            t("addons.widgets.title"),
            self.panel.tiles.len(),
            LIMIT
        )));
        if self.panel.tiles.is_empty() {
            return bar;
        }
        let mut list = row();
        for (i, tile) in self.panel.tiles.iter().enumerate() {
            let p = &tile.parts[0];
            let drag = Move {
                owner: cx.entity_id(),
                index: i,
            };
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
            .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
            .drag_over::<Move>(move |s, _, _, _| s.border_color(accent).bg(accent.opacity(0.25)))
            .on_drop(cx.listener(move |ed, d: &Move, w, cx| {
                if d.owner == cx.entity_id() && d.index < ed.panel.tiles.len() {
                    ed.selection = d.index;
                    ed.layer = 0;
                    ed.edit(Edit::Move(i), w, cx);
                    cx.stop_propagation();
                }
            }));
            list = list.child(item);
        }
        bar = bar.child(list);
        bar
    }
    pub(super) fn gallery(&self, width: f32, cx: &Context<Self>) -> Div {
        let mut grid = row();
        let count = (width / 9.2).floor().clamp(2., 5.);
        for (i, s) in SOURCES.into_iter().enumerate() {
            let mut button = button(format!("widget-add-{i}"), s.name(), false, Edit::Add(s), cx)
                .flex_col_reverse()
                .py_1()
                .gap_1()
                .w(rems((width - 0.4) / count - 0.3));
            button = button.child(thumbnail(s, i, cx));
            grid = grid.child(button);
        }
        let heading = if self.append {
            t("addons.widgets.combine")
        } else {
            t("addons.widgets.add")
        };
        v_flex().w_full().gap_2().child(label(heading)).child(grid)
    }
}
