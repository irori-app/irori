//! A shelf's strip of covers, shared by Home's Shelves, Cinema and Spotlight
//! layouts. Covers in a strip are equally tall; wide art keeps its own width,
//! so a 920×430 banner and a 16:9 one sit side by side, both whole.

use super::glyphs::{active_kind, glyph};
use crate::layout::SHELF_HEADING;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, Context, IntoElement as _, ParentElement as _, SharedString,
    SpringAnimation, Styled as _, Window, div, rems,
};
use gpui_kit::{
    ClickEvent, Hsla, InteractiveElement as _, Role, StatefulInteractiveElement as _, px,
};
use irori_ui::i18n::t;
use irori_ui::{gamepad::GamepadInput, models};
use irori_ui_bigpicture::composition;

use super::tile::{Cover, CoverSlot, wide_ratio};
use super::{BigPictureView, Colors, HomeFocus, uses_shelf_rail};
use crate::layout::strip::{StripTrack, strip_last_start};
use crate::layout::{FOCUS_SCALE, Metrics, TILE_GAP, strip_range, strip_tiles};
use crate::theme::CoverShape;

impl BigPictureView {
    /// A shelf's covers in a strip that glides to keep the focused one
    /// leading; only the covers in view and a few beside them are built.
    pub(super) fn render_strip_covers(
        &self,
        row_ix: usize,
        focused: Option<(usize, usize)>,
        (tile, shape, explicit_ratio): (f32, CoverShape, Option<f32>),
        (c, m): (Colors, Metrics),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let kind = row.kind.clone();
        let games = self.home_games(row_ix);
        if games.is_empty() {
            return h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .h_full()
                .px(rems(m.gutter))
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        let (tile, ratio_override) = match explicit_ratio {
            Some(r) => (tile, Some(r)),
            None => self.row_cover_dims(row_ix, tile, shape, m, cx),
        };
        let col = self.grid.column(row_ix).min(games.len().saturating_sub(1));
        let height = tile * ratio_override.unwrap_or_else(|| shape.ratio());
        // Every cover is as tall as the next; a wide one is as wide as its art.
        let wide_ratio =
            |ix: usize| (shape == CoverShape::Landscape).then(|| wide_ratio(&games[ix], cx));
        let width = |ix: usize| wide_ratio(ix).map_or(tile, |ratio| height / ratio);
        // No cover is narrower than `tile`, so at most this many show.
        let shown = strip_tiles(m.width, m.gutter, tile);
        let start = col.min(strip_last_start(games.len(), m.width - m.gutter, width));
        let range = strip_range(start, games.len(), shown, 2);
        let track = StripTrack::new(range.start, range.clone().map(width), tile);
        let sizes: Vec<(f32, Option<f32>)> = range
            .clone()
            .map(|ix| (width(ix), wide_ratio(ix).or(ratio_override)))
            .collect();
        let games_focused =
            !(uses_shelf_rail(self.look.layout()) && self.home_focus == HomeFocus::ShelfBar);
        let tiles: Vec<AnyElement> = range
            .zip(sizes)
            .map(|(ix, (width, ratio_override))| {
                let game = games[ix].clone();
                let key = game.id().key();
                self.render_cover(
                    Cover {
                        game,
                        id: SharedString::from(format!("bp-tile-{}-{key}", kind.id())),
                        width,
                        scale: FOCUS_SCALE,
                        shape,
                        ratio_override,
                        expand_wide: self.shelves_expand_wide(),
                        gap: TILE_GAP,
                        focused: games_focused
                            && focused == Some((row_ix, ix))
                            && self.overlay.is_none(),
                        slot: CoverSlot::Shelf {
                            row: row_ix,
                            col: ix,
                        },
                    },
                    c,
                    window,
                    cx,
                )
            })
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .h_full()
            .relative()
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(tiles)
                    .with_spring(
                        SharedString::from(format!("bp-shelf-scroll-{}", kind.id())),
                        SpringAnimation::new(composition::travel(self.look.layout()))
                            .to(start as f32),
                        move |el, v: f32| el.left(rems(m.gutter - track.offset(v))),
                    ),
            )
            .into_any_element()
    }
    /// The active category stays directly above the focused box.
    pub(super) fn collection_axis(
        &self,
        row: usize,
        m: Metrics,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let anchor = m.gutter + Self::axis_width(m) * 0.5;
        let first = row.saturating_sub(4);
        let user = models(cx).library.read(cx).user.clone();
        let mut buttons = Vec::new();
        for (i, r) in self.rows.iter().enumerate().skip(first).take(14) {
            let active = i == row;
            let title = if matches!(r.kind, crate::model::RowKind::RecentlyAdded) {
                t("bigpicture.search.recent")
            } else {
                r.kind.title()
            };
            let accent = r.kind.colour(&user, cx).unwrap_or(c.ring);
            let icon = Icon::new(r.kind.icon(&user)).large().text_color(if active {
                accent
            } else {
                c.foreground
            });
            let tab = gpui_kit::component::v_flex()
                .id(("bp-category", i))
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(title.clone())
                .items_center()
                .gap_1()
                .w(rems(9.))
                .flex_none()
                .cursor_pointer()
                .on_click(cx.listener(move |v, _: &ClickEvent, w, cx| v.select_shelf(i, w, cx)))
                .child(
                    h_flex()
                        .justify_center()
                        .items_center()
                        .size(rems(3.0))
                        .rounded_full()
                        .bg(if active {
                            accent.opacity(0.24)
                        } else {
                            c.background.opacity(0.8)
                        })
                        .border_2()
                        .border_color(if active { accent } else { c.border })
                        .child(icon)
                        .relative()
                        .with_spring(
                            ("bp-axis-focus", i),
                            irori_ui::motion::emphasis(active),
                            |el, f| el.top(rems(0.16 * (1. - f))),
                        ),
                )
                .child(
                    div()
                        .max_w(rems(8.7))
                        .truncate()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(title),
                )
                .opacity(if active { 1. } else { 0.67 })
                .hover(|d| d.opacity(1.));
            buttons.push(tab);
        }
        let spring = SpringAnimation::new(composition::travel(self.look.layout())).to(row as f32);
        let track = h_flex().absolute().top_0().children(buttons).with_spring(
            "bp-collection-slide",
            spring,
            move |el, x| el.left(rems(anchor + (first as f32 - x - 0.5) * 9.)),
        );
        div()
            .id("bp-axis-shelves")
            .role(Role::TabList)
            .size_full()
            .overflow_hidden()
            .relative()
            .child(track)
            .into_any_element()
    }

    /// Up enters the rail, Left/Right browse collections, Down returns.
    pub(super) fn shelf_switcher(
        &self,
        row_ix: usize,
        centered: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.rows.is_empty() {
            return div().into_any_element();
        }
        let user = models(cx).library.read(cx).user.clone();
        let rail_focused = self.home_focus == HomeFocus::ShelfBar && self.overlay.is_none();

        let first = row_ix.saturating_sub(1);
        let mut items: Vec<AnyElement> = Vec::new();
        let mut was_builtin = false;

        let rail_pill = |id: SharedString, bg: Hsla, border: Hsla, fg: Hsla| {
            h_flex()
                .id(id)
                .flex_shrink_0()
                .h(rems(2.0))
                .px_3()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .border_1()
                .bg(bg)
                .border_color(border)
                .text_sm()
                .text_color(fg)
                .cursor_pointer()
        };

        for (i, row) in self.rows.iter().enumerate().skip(first).take(16) {
            if was_builtin && row.kind.is_collection() {
                items.push(
                    div()
                        .flex_shrink_0()
                        .w(px(1.))
                        .h(rems(1.1))
                        .mx_0p5()
                        .bg(c.border.opacity(0.7))
                        .into_any_element(),
                );
            }
            was_builtin = !row.kind.is_collection();
            let active = i == row_ix;
            let focused_pill = active && rail_focused;
            let tint = row.kind.colour(&user, cx);
            let count = self.home_games(i).len();
            let title = if matches!(row.kind, crate::model::RowKind::RecentlyAdded) {
                t("bigpicture.search.recent")
            } else {
                row.kind.title()
            };
            let fg = if focused_pill {
                c.background
            } else {
                c.foreground
            };
            let bg = if focused_pill {
                c.foreground
            } else {
                c.background.opacity(if active { 0.85 } else { 0.56 })
            };
            let border = if active {
                tint.unwrap_or(c.foreground)
            } else {
                c.foreground.opacity(0.15)
            };
            let icon_fg = if focused_pill { fg } else { tint.unwrap_or(fg) };
            items.push(
                rail_pill(
                    format!("bp-shelf-pill-{}", row.kind.id()).into(),
                    bg,
                    border,
                    fg,
                )
                .role(Role::Tab)
                .aria_label(title.clone())
                .aria_selected(active)
                .when(focused_pill, |d| d.aria_active_descendant())
                .map(|d| {
                    if active {
                        d.font_bold()
                    } else {
                        d.font_semibold()
                            .hover(|s| s.bg(c.foreground.opacity(0.12)).text_color(c.foreground))
                    }
                })
                .child(Icon::new(row.kind.icon(&user)).xsmall().text_color(icon_fg))
                .child(div().max_w(rems(10.)).truncate().child(title))
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_sm()
                            .opacity(0.75)
                            .child(count.to_string()),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.select_shelf(i, window, cx);
                }))
                .into_any_element(),
            );
        }

        let active_query = (!self.home_search.query.is_empty()).then(|| {
            rail_pill(
                "bp-home-search-badge".into(),
                c.primary.opacity(0.2),
                c.primary.opacity(0.55),
                c.foreground,
            )
            .role(Role::Button)
            .aria_label(t("bigpicture.osk.clear"))
            .font_semibold()
            .hover(|s| s.bg(c.primary.opacity(0.3)))
            .child(Icon::new(IconName::Search).xsmall().text_color(c.primary))
            .child(SharedString::from(format!(
                "\"{}\"",
                self.home_search.query
            )))
            .child(
                Icon::new(IconName::Close)
                    .xsmall()
                    .text_color(c.muted_foreground),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.clear_home_search(window, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
        });

        let show_triggers = self.rows.len() > 1;
        let kind = show_triggers.then(|| active_kind(cx)).flatten();

        h_flex()
            .id("bp-shelf-switcher")
            .role(Role::TabList)
            .h(rems(SHELF_HEADING))
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .overflow_hidden()
            .when(centered && self.rows.len() <= 3, |d| d.justify_center())
            .when(show_triggers, |d| {
                d.child(glyph(GamepadInput::PrevTrigger, kind, c, cx))
            })
            .children(items)
            .when(show_triggers, |d| {
                d.child(glyph(GamepadInput::NextTrigger, kind, c, cx))
            })
            .when_some(active_query, |d, badge| d.child(badge))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "strip_tests.rs"]
mod tests;
