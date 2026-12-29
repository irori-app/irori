//! Presentation of the physical collection and its temporary, offset-only
//! letter index. The owning feature keeps navigation, media and focus state.
mod index;
mod paging;
mod stage;
pub use index::Index;

/// A single opaque quad is sufficient before the game backdrop is ready.
/// Read the resolved colour only. Swapping focus never schedules a blur.
pub fn light(c: Colors, game: Option<&GameInfo>, cx: &App) -> gpui_kit::Background {
    let tone = game
        .and_then(|g| {
            let cached = |url| irori_ui::art::ambient_cached(url, cx);
            g.hero_art()
                .and_then(cached)
                .or_else(|| g.cover_art().and_then(cached))
        })
        .map(|a| irori_ui::style::art_tint(a.rgb, cx))
        .unwrap_or(c.primary);
    gpui_kit::linear_gradient(
        114.,
        gpui_kit::linear_color_stop(c.background, 0.14),
        gpui_kit::linear_color_stop(c.popover.blend(tone.opacity(0.108)), 1.),
    )
}

/// Use the same spine stock in the shelf, grid, menu and details.
pub fn edition(c: Colors, title: &str) -> irori_ui::surface::Jacket {
    let seed = title
        .bytes()
        .take(48)
        .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
    let tones = [c.primary, c.yellow, c.red, c.blue, c.green, c.magenta];
    let paper = c.popover.blend(tones[seed % tones.len()].opacity(0.26));
    irori_ui::surface::Jacket {
        top: paper,
        base: c.popover,
        ink: c.foreground,
        accent: c.ring,
    }
}

use crate::{Colors, layout::Metrics, theme::CoverShape};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use gpui_kit::{App, Entity};
use irori_core::{GameId, GameInfo};
use irori_ui::art::LruImageCache;
use irori_ui::i18n::t;
use std::sync::Arc;

/// All callbacks carry the identity they displayed, never a reference to a
/// borrowed snapshot. A stale selection is checked by the owner.
pub enum Action {
    OpenIndex,
    Back,
    Jump(usize, char, usize),
    Details {
        row: usize,
        col: usize,
        id: GameId,
        item: Option<usize>,
    },
    Case(GameId),
}

pub trait Host: Sized + 'static {
    fn games(&self, row: usize) -> &[Arc<GameInfo>];
    fn facts(game: &GameInfo, cx: &App) -> SharedString;
    fn shelf_focused(&self) -> bool;
    fn settled(&self, id: &GameId) -> bool;
    fn expand(&self) -> bool {
        false
    }
    fn shape(&self) -> CoverShape;
    fn cache(&self) -> &Entity<LruImageCache>;
    fn preview(&self, id: &GameId, w: f32, h: f32, c: Colors, cx: &App) -> Option<AnyElement>;
    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>);
}

pub fn hearth_index_view<T: Host>(
    host: &T,
    index: &Index,
    c: Colors,
    m: Metrics,
    cx: &mut Context<T>,
) -> AnyElement {
    let row = index.row;
    let cols = index.columns();
    let room = (m.width - 2.0 * m.gutter).max(1.);
    let (slots, arrows) = paging::rail(room, index.groups.len());
    let first = arrows.then(|| paging::turn(index, false, slots, c, cx));
    let last = arrows.then(|| paging::turn(index, true, slots, c, cx));
    let letters = index::visible(index.letter, index.groups.len(), slots).filter_map(|i| {
        let letter = index.groups.get(i)?.0;
        let selected = i == index.letter;
        let label = SharedString::from(letter.to_string());
        Some(
            h_flex()
                .id(ElementId::Name(format!("hearth-letter-{i}").into()))
                .role(Role::Button)
                .aria_label(label.clone())
                .when(selected && index.item.is_none(), |d| {
                    d.aria_active_descendant()
                })
                .w(rems(2.7))
                .h(rems(2.4))
                .rounded(c.radius)
                .justify_center()
                .text_color(c.foreground)
                .when(selected, |d| {
                    d.bg(c.primary)
                        .text_color(c.primary_foreground)
                        .when(index.item.is_none(), |d| {
                            d.border_2().border_color(c.foreground)
                        })
                })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.act(Action::Jump(i, letter, 0), window, cx);
                })),
        )
    });
    let letters = h_flex()
        .gap(rems(0.35))
        .items_center()
        .flex_shrink_0()
        .h(rems(3.1))
        .overflow_hidden()
        .child(
            h_flex()
                .id("hearth-index-back")
                .role(Role::Button)
                .aria_label(t("bigpicture.hint.back"))
                .h(rems(2.4))
                .px_2()
                .rounded(c.radius)
                .bg(c.muted)
                .cursor_pointer()
                .max_w(rems(7.0))
                .child(div().truncate().child(t("bigpicture.hint.back")))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.act(Action::Back, window, cx);
                })),
        )
        .children(first)
        .children(letters)
        .children(last);
    let item_height = if m.compact { 3.8 } else { 4.8 };
    let (shown, paginated) = paging::row_count(m.area(), item_height, cols.len());
    let range = index::visible(index.item.unwrap_or(0), cols.len(), shown);
    let footer = paginated.then(|| paging::footer(index, range.clone(), c, cx));
    let items = range.filter_map(|i| {
        let col = *cols.get(i)?;
        let game = host.games(row).get(col)?;
        let id = game.id();
        let active = index.item == Some(i);
        let title = SharedString::from(game.title.clone());
        let facts = T::facts(game, cx);
        Some(
            h_flex()
                .id(ElementId::Name(format!("hearth-entry-{row}-{col}").into()))
                .role(Role::Button)
                .aria_label(SharedString::from(format!("{title} · {facts}")))
                .when(active, |d| d.aria_active_descendant())
                .w_full()
                .h(rems(item_height))
                .flex_shrink_0()
                .overflow_hidden()
                .items_center()
                .gap_3()
                .px_3()
                .rounded(c.radius)
                .border_2()
                .border_color(if active { c.ring } else { c.background })
                .when(active, |d| {
                    d.bg(gpui_kit::linear_gradient(
                        90.,
                        gpui_kit::linear_color_stop(c.muted.blend(c.primary.opacity(0.16)), 0.),
                        gpui_kit::linear_color_stop(c.popover, 1.),
                    ))
                })
                .cursor_pointer()
                .hover(move |s| s.bg(c.muted))
                .child(paging::ordinal(i + 1, active, c))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .font_bold()
                                .line_clamp(if m.compact { 1 } else { 2 })
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .text_color(c.muted_foreground)
                                .child(facts),
                        ),
                )
                .children(paging::store(game, c))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if !crate::model::click_acts(event.click_count()) {
                        return;
                    }
                    this.act(
                        Action::Details {
                            row,
                            col,
                            id: id.clone(),
                            item: Some(i),
                        },
                        window,
                        cx,
                    );
                })),
        )
    });
    v_flex()
        .id("hearth-index")
        .size_full()
        .overflow_hidden()
        .bg(c.background)
        .px(rems(m.gutter))
        .py_2()
        .text_color(c.foreground)
        .child(letters)
        .children(items)
        .children(footer)
        .into_any_element()
}

pub fn render<T: Host>(
    host: &T,
    (row, col): (usize, usize),
    tabs: AnyElement,
    c: Colors,
    m: Metrics,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let stage = stage::hearth_stage(host, (row, col), c, m, window, cx);
    let info = host.games(row).get(col).map(|game| {
        let facts = T::facts(game, cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(rems(if m.compact { 1.15 } else { 1.65 }))
                    .line_height(rems(if m.compact { 1.4 } else { 2.0 }))
                    .font_bold()
                    .line_clamp(if m.compact { 1 } else { 2 })
                    .child(game.title.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .truncate()
                    .text_color(c.muted_foreground)
                    .child(facts),
            )
    });
    v_flex()
        .id("hearth-shelves")
        .size_full()
        .overflow_hidden()
        .text_color(c.foreground)
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .px(rems(m.gutter))
                .child(tabs),
        )
        .child(stage)
        .child(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .h(rems(if m.compact { 4.0 } else { 6.7 }))
                .px(rems(m.gutter))
                .py_2()
                .gap_3()
                .bg(c.background)
                .children(info)
                .when(m.width > 37., |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_sm()
                            .text_color(c.muted_foreground)
                            .child(format!("{} / {}", col + 1, host.games(row).len())),
                    )
                })
                .child(
                    h_flex()
                        .id("hearth-index-open")
                        .role(Role::Button)
                        .aria_label(t("bigpicture.sort.title"))
                        .flex_shrink_0()
                        .h(rems(2.5))
                        .px_3()
                        .rounded(c.radius)
                        .border_1()
                        .border_color(c.primary)
                        .text_color(c.ring)
                        .hover(move |d| d.bg(c.primary).text_color(c.primary_foreground))
                        .cursor_pointer()
                        .max_w(rems(13.))
                        .child(div().truncate().child(t("bigpicture.sort.title")))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.act(Action::OpenIndex, window, cx);
                        })),
                ),
        )
        .into_any_element()
}
