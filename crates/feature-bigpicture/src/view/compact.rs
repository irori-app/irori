//! Home's Compact layout, for small screens such as the Steam Deck's: the
//! shelves as chips along the top, the focused shelf as a list of titles,
//! and the focused game's cover and facts beside it. Up and Down run along
//! the list; Left and Right change the shelf. Only the rows near the view
//! are built.

use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::{GameInfo, Runner};
use irori_ui::components::{art_img, art_img_cover, physical_width};
use irori_ui::models;

use super::glyphs::{active_kind, glyph};
use super::home::{InfoStyle, spring_scroll_y};
use super::tile::{CoverSlot, wide_art_is_cut, wide_ratio};
use super::{BigPictureView, Colors};
use crate::layout::home::{LIST_ROW, SHELF_CHIPS};
use crate::layout::{Metrics, end_scroll, list_scroll, strip_start};
use crate::theme::CoverShape;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::animated_art::whole_art_fill;

/// Shelf chips shown before the focused one when there are many.
const CHIPS_BEFORE: usize = 2;

/// `height / width` of `game`'s cover: wide art keeps its own shape.
fn own_ratio(game: &GameInfo, shape: CoverShape, cx: &App) -> f32 {
    match shape {
        CoverShape::Landscape => wide_ratio(game, cx),
        _ => shape.ratio(),
    }
}

/// Width, height and corners of a list row's thumbnail. Titles line up, so
/// wide art is as wide as the others and lower instead.
fn thumb_box(
    game: &GameInfo,
    shape: CoverShape,
    ratio: f32,
    c: Colors,
    cx: &App,
) -> (f32, f32, Pixels) {
    let height = LIST_ROW * 0.8;
    if shape == CoverShape::Landscape {
        let width = height / shape.ratio().max(0.75);
        return (
            width,
            height.min(width * own_ratio(game, shape, cx)),
            c.radius,
        );
    }
    let width = (height / ratio).clamp(height * 0.62, height * 1.65);
    (width, height, c.radius)
}

impl BigPictureView {
    pub(super) fn cover_art_box(
        &self,
        game: &GameInfo,
        shape: CoverShape,
        (w, h, radius): (f32, f32, Pixels),
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let card_ratio = if w > 0.0 { h / w } else { 1.0 };
        let art_url =
            shape.art_for_ratio(game, card_ratio, |u| irori_ui::art::cached_aspect(u, cx));
        let whole = shape == CoverShape::Landscape && wide_art_is_cut(game, card_ratio, cx);
        let contain = !whole
            && art_url
                .and_then(|u| irori_ui::art::cached_aspect(u, cx))
                .is_some_and(|aspect| {
                    crate::theme::cover_aspect::should_contain_cover(
                        card_ratio,
                        aspect,
                        game.runner() == Runner::Emulation,
                    )
                });
        let art = art_url.and_then(|url| {
            if contain {
                art_img(url, physical_width(rems(w.max(h)), window), false, cx)
            } else {
                art_img_cover(
                    url,
                    physical_width(rems(w), window),
                    physical_width(rems(h), window),
                    false,
                    cx,
                )
            }
        });
        let fill = art_url
            .filter(|_| whole && art.is_some())
            .and_then(|url| whole_art_fill(url, radius, false, c, cx));
        let transparent_contain = contain && art.is_some();
        div()
            .relative()
            .flex_shrink_0()
            .w(rems(w))
            .h(rems(h))
            .overflow_hidden()
            .rounded(radius)
            .when(!transparent_contain, |d| d.bg(c.muted))
            .children(fill)
            .children(art.map(|img| {
                let img = img.image_cache(&self.image_cache).relative().size_full();
                if whole {
                    img.object_fit(ObjectFit::Contain).into_any_element()
                } else {
                    let fit = if contain {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    };
                    div()
                        .size_full()
                        .when(contain, |d| d.p_1())
                        .child(img.rounded(radius).object_fit(fit))
                        .into_any_element()
                }
            }))
    }

    fn render_compact_detail(
        &self,
        game: &std::sync::Arc<GameInfo>,
        (shape, ratio): (CoverShape, f32),
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let layout = m.compact_layout();
        let side = (m.width - layout.list_w - 3.0 * m.gutter).max(12.0);
        let style = InfoStyle {
            title: 2.0,
            logo: 0.0,
            lines: if m.compact { 2 } else { 4 },
            centered: false,
            max_w: side,
        };
        let effective_ratio = if shape == CoverShape::Landscape {
            own_ratio(game, shape, cx)
        } else {
            ratio
        };
        let mut cover_w = layout.cover_w;
        let mut cover_h = cover_w * effective_ratio;
        let max_h = layout.list_h * 0.56;
        if cover_h > max_h {
            cover_h = max_h;
            cover_w = cover_h / effective_ratio;
        }
        let media = self
            .render_preview_box(
                &game.id(),
                side,
                layout.list_h * 0.52,
                c.radius_lg,
                c.foreground.opacity(0.16),
                cx,
            )
            .map(|card| {
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(card)
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                self.cover_art_box(game, shape, (cover_w, cover_h, c.radius_lg), c, window, cx)
                    .shadow_lg()
                    .into_any_element()
            });
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_4()
            .child(media)
            .child(self.game_info(game, style, c, window, cx))
    }

    fn render_compact_chips(
        &self,
        row_ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let user = models(cx).library.read(cx).user.clone();
        self.rows
            .iter()
            .enumerate()
            .skip(row_ix.saturating_sub(CHIPS_BEFORE))
            .map(|(i, row)| {
                let current = i == row_ix;
                let tint = row.kind.colour(&user, cx);
                let icon_color = if current {
                    c.background
                } else {
                    tint.unwrap_or_else(|| c.foreground.opacity(0.75))
                };
                h_flex()
                    .id(SharedString::from(format!(
                        "bp-compact-chip-{}",
                        row.kind.id()
                    )))
                    .role(Role::Tab)
                    .aria_selected(current)
                    .flex_shrink_0()
                    .px_3p5()
                    .py_1()
                    .gap_1p5()
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_lg()
                    .map(|d| {
                        if current {
                            d.bg(c.foreground).text_color(c.background).font_bold()
                        } else {
                            d.bg(c.foreground.opacity(0.1))
                                .text_color(c.foreground.opacity(0.8))
                        }
                    })
                    .child(
                        Icon::new(row.kind.icon(&user))
                            .xsmall()
                            .text_color(icon_color),
                    )
                    .child(row.kind.title())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_shelf(i, window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_compact(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = m.compact_layout();
        let (row_ix, col) = self.home_focused().unwrap_or((0, 0));
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, CoverShape::Portrait, cx);
        let game = self.tab_game().cloned();

        let chips = self.render_compact_chips(row_ix, c, cx);

        let mut rows: Vec<AnyElement> = Vec::new();
        let games = self.home_games(row_ix);
        let len = games.len();
        let scroll = end_scroll(
            list_scroll(col, None, LIST_ROW, 0.0, layout.list_h),
            len as f32 * LIST_ROW,
            layout.list_h,
        );
        if let Some(row) = self.rows.get(row_ix) {
            let shown = (layout.list_h / LIST_ROW).ceil() as usize;
            let start = strip_start((scroll / LIST_ROW) as usize, len, shown);
            let (from, to) = (start.saturating_sub(3), (start + shown + 3).min(len));
            for (ix, game) in games.iter().enumerate().take(to).skip(from) {
                let current = ix == col && self.overlay.is_none() && self.look.editor.is_none();
                let state = Self::game_state(game, cx);
                let slot = CoverSlot::Shelf {
                    row: row_ix,
                    col: ix,
                };
                rows.push(
                    h_flex()
                        .id(SharedString::from(format!(
                            "bp-compact-{}-{}",
                            row.kind.id(),
                            game.id().key()
                        )))
                        .role(Role::ListBoxOption)
                        .aria_label(SharedString::from(game.title.clone()))
                        .aria_selected(current)
                        .when(current, |d| d.aria_active_descendant())
                        .absolute()
                        .top(rems(ix as f32 * LIST_ROW))
                        .left_0()
                        .right_0()
                        .h(rems(LIST_ROW))
                        .px_3()
                        .gap_3()
                        .items_center()
                        .rounded(c.radius_lg)
                        .cursor_pointer()
                        .text_color(if current { c.background } else { c.foreground })
                        .when(current, |d| d.bg(c.foreground))
                        .child(self.cover_art_box(
                            game,
                            eff_shape,
                            thumb_box(game, eff_shape, ratio, c, cx),
                            c,
                            window,
                            cx,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_lg()
                                        .font_semibold()
                                        .child(game.title.clone()),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .opacity(if current { 0.85 } else { 0.65 })
                                        .child(Self::meta_line(game, state, true, cx)),
                                ),
                        )
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.click_cover(slot, event.click_count(), cx);
                            this.focus.focus(window, cx);
                        }))
                        .into_any_element(),
                );
            }
        }

        let detail = game
            .as_ref()
            .map(|game| self.render_compact_detail(game, (eff_shape, ratio), c, m, window, cx));

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .id("bp-compact-shelves")
                    .role(Role::TabList)
                    .h(rems(SHELF_CHIPS))
                    .flex_shrink_0()
                    .px(rems(m.gutter))
                    .gap_2()
                    .items_center()
                    .overflow_hidden()
                    .when(self.rows.len() > 1, |d| {
                        d.child(glyph(GamepadInput::PrevTrigger, active_kind(cx), c, cx))
                    })
                    .children(chips)
                    .when(self.rows.len() > 1, |d| {
                        d.child(glyph(GamepadInput::NextTrigger, active_kind(cx), c, cx))
                    }),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .px(rems(m.gutter))
                    .gap(rems(m.gutter))
                    .items_start()
                    .child(
                        div()
                            .id("bp-compact-list")
                            .role(Role::ListBox)
                            .flex_shrink_0()
                            .w(rems(layout.list_w))
                            .h(rems(layout.list_h))
                            .relative()
                            .overflow_hidden()
                            .child(spring_scroll_y(
                                "bp-compact-scroll",
                                scroll,
                                |v| -v,
                                div().absolute().left_0().right_0().children(rows),
                            )),
                    )
                    .children(detail),
            )
            .into_any_element()
    }
}
