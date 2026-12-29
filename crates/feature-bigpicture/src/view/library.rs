//! The Library tab: filter pills (Show, Sort, Install, Search), the focused
//! game's title with metadata pills and its place in the list, and a grid of
//! covers whose focused row leads and glides into place. Only rows near the
//! view are built, so a library of thousands stays cheap.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::home::spring_scroll_y;
use super::tab_rail::bp_neutral_pill;
use super::tile::{Cover, CoverSlot};
use super::{BigPictureView, Colors, LibraryFocus};
use crate::layout::{
    CHIPS, GRID_FOCUS_SCALE, GRID_HEADER, Metrics, TILE_GAP, strip_range, strip_start,
};
use crate::model::{Chip, Show, Sort, StatusFilter};
use crate::text::store_name;

impl BigPictureView {
    fn chip_value(&self, chip: Chip) -> SharedString {
        let filter = &self.library.filter;
        match chip {
            Chip::Show => filter.show.clone().label(),
            Chip::Sort => filter.sort.label(),
            Chip::Status => filter.status.label(),
            Chip::Search if filter.query.is_empty() => SharedString::default(),
            Chip::Search => SharedString::from(filter.query.clone()),
        }
    }

    fn chip_is_filtered(&self, chip: Chip) -> bool {
        let filter = &self.library.filter;
        match chip {
            Chip::Show => filter.show != Show::All,
            Chip::Sort => filter.sort != Sort::Title,
            Chip::Status => filter.status != StatusFilter::Any,
            Chip::Search => !filter.query.is_empty(),
        }
    }

    fn render_chip(&self, ix: usize, chip: Chip, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.library.focus == LibraryFocus::Chips(ix)
            && self.overlay.is_none()
            && !self.library.searching
            && self.library.osk.is_none();
        let value = self.chip_value(chip);
        let filtered = self.chip_is_filtered(chip);
        let is_search = chip == Chip::Search;
        let show_label = !is_search || value.is_empty();
        let aria = if value.is_empty() {
            chip.label()
        } else {
            SharedString::from(format!("{}: {value}", chip.label()))
        };
        let (bg, border, fg, hover_bg) = if focused {
            (c.foreground, c.foreground, c.background, None)
        } else if filtered {
            (
                c.primary.opacity(0.16),
                c.primary.opacity(0.45),
                c.foreground,
                Some(c.primary.opacity(0.24)),
            )
        } else {
            (
                c.foreground.opacity(0.08),
                c.foreground.opacity(0.1),
                c.foreground,
                Some(c.foreground.opacity(0.14)),
            )
        };
        h_flex()
            .id(chip.id())
            .role(Role::Button)
            .aria_label(aria)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .flex_shrink_0()
            .max_w(rems(22.))
            .min_w_0()
            .when(is_search, |d| d.min_w(rems(13.)).justify_between())
            .h(rems(2.5))
            .px_3p5()
            .gap_2()
            .items_center()
            .rounded_full()
            .when(c.hearth, |d| d.rounded(rems(0.4)))
            .border_1()
            .cursor_pointer()
            .text_sm()
            .bg(bg)
            .border_color(border)
            .text_color(fg)
            .when_some(hover_bg, |d, h| d.hover(move |s| s.bg(h)))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(chip.icon()).xsmall().opacity(0.8))
                    .when(show_label, |d| {
                        d.child(div().flex_shrink_0().opacity(0.72).child(chip.label()))
                    })
                    .when(!value.is_empty(), |d| {
                        d.child(div().min_w_0().truncate().font_bold().child(value))
                    }),
            )
            .when(is_search && filtered, |d| {
                d.child(
                    div()
                        .id("bp-chip-search-clear")
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rems(1.35))
                        .rounded_full()
                        .bg(if focused {
                            c.background.opacity(0.18)
                        } else {
                            c.foreground.opacity(0.14)
                        })
                        .child(Icon::new(IconName::X).xsmall())
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.library
                                .search
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            this.refresh(cx);
                            this.after_focus_change(cx);
                            this.focus.focus(window, cx);
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                // Mouse click always counts as keyboard/mouse input (never opens OSK).
                irori_ui_bigpicture::gamepad_ext::set_last_input_source(
                    irori_ui::gamepad::InputSource::Keyboard,
                );
                this.last_input_source = irori_ui::gamepad::InputSource::Keyboard;
                this.activate_chip(chip, false, window, cx);
                if chip != Chip::Search {
                    this.focus.focus(window, cx);
                }
            }))
            .into_any_element()
    }

    /// The keyboard search field, drawn on an opaque surface over the filter
    /// row outside the `BigPicture` key context, so typed letters reach the
    /// field cleanly without chip bleed-through.
    pub(super) fn render_search(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = self.library.games.len();
        let match_label = if count == 1 {
            t("bigpicture.search.matches_one")
        } else {
            t_args(
                "bigpicture.search.matches_other",
                &[("count", count.to_string().as_str())],
            )
        };
        let recents = self
            .library
            .filter
            .query
            .is_empty()
            .then(|| self.render_recent_search_chips(false, None, c, cx))
            .flatten();
        h_flex()
            .id("bp-search")
            .key_context(crate::SEARCH_CONTEXT)
            .on_action(
                cx.listener(|this, _: &crate::CloseSearch, window, cx| {
                    this.close_search(window, cx)
                }),
            )
            .absolute()
            .left_0()
            .right_0()
            .top(rems(m.top_bar))
            .h(rems(CHIPS))
            .px(rems(m.gutter))
            .gap_3()
            .items_center()
            .bg(c.background)
            .when(c.hearth, |d| d.border_b_2().border_color(c.primary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(rems(42.))
                    .text_xl()
                    .child(Input::new(&self.library.search).large().cleanable(true)),
            )
            .child(
                bp_neutral_pill(match_label, c)
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .text_sm(),
            )
            .when_some(recents, |d, chips| {
                d.child(div().flex_1().min_w_0().overflow_hidden().child(chips))
            })
    }

    pub(super) fn render_library(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut chips: Vec<AnyElement> = Vec::with_capacity(Chip::ALL.len() + 1);
        for (ix, chip) in Chip::ALL.into_iter().enumerate() {
            if chip == Chip::Search {
                chips.push(div().flex_1().min_w_2().into_any_element());
            }
            chips.push(self.render_chip(ix, chip, c, cx));
        }

        let len = self.library.games.len();
        let ix = self.library.ix.min(len.saturating_sub(1));
        let in_grid = self.library.focus == LibraryFocus::Grid
            && self.library.osk.is_none()
            && !self.library.searching;
        let focused_game = self.library.games.get(ix).cloned();

        let cols = m.grid_cols;
        let rows = len.div_ceil(cols);
        let shape = self.look.theme().covers.shape;
        let ratio_override = self.library_cover_ratio(shape, cx);
        let eff_ratio = ratio_override.unwrap_or(m.ratio);
        let row_h = m.grid_tile * eff_ratio * GRID_FOCUS_SCALE + TILE_GAP;
        let shown = ((m.grid_height() / row_h).floor() as usize).max(1);
        let start = strip_start(ix / cols, rows, shown);
        let range = strip_range(start, rows, shown + 1, 1);
        let first = range.start;
        let grid_rows: Vec<_> = range
            .map(|row| {
                let tiles: Vec<AnyElement> = (row * cols..((row + 1) * cols).min(len))
                    .map(|i| {
                        let game = self.library.games[i].clone();
                        let key = game.id().key();
                        self.render_cover(
                            Cover {
                                game,
                                id: SharedString::from(format!("bp-grid-{key}")),
                                width: m.grid_tile,
                                scale: GRID_FOCUS_SCALE,
                                shape,
                                ratio_override,
                                expand_wide: false,
                                gap: TILE_GAP,
                                focused: in_grid && i == ix && self.overlay.is_none(),
                                slot: CoverSlot::Grid(i),
                            },
                            c,
                            window,
                            cx,
                        )
                    })
                    .collect();
                h_flex().h(rems(row_h)).items_center().children(tiles)
            })
            .collect();

        let header = h_flex()
            .h(rems(GRID_HEADER))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_4()
            .items_center()
            .justify_between()
            .min_w_0()
            .when_some(focused_game, |d, game| {
                let state = Self::game_state(&game, cx);
                let (installed_label, playtime) = Self::game_facts_labels(&game, state, cx);
                let ach_badge =
                    irori_ui_bigpicture::page_helpers::library_achievement_badge(&game, c, cx);
                d.child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2p5()
                        .items_center()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .map(|d| c.binding(d))
                                .text_size(rems(if m.compact { 1.4 } else { 1.75 }))
                                .font_extrabold()
                                .child(game.title.clone()),
                        )
                        .when(m.compact && c.hearth, |h| {
                            h.child(
                                div()
                                    .max_w(rems(8.))
                                    .truncate()
                                    .text_sm()
                                    .text_color(c.muted_foreground)
                                    .child(store_name(game.runner())),
                            )
                        })
                        .when(!m.compact, |h| {
                            let pill = |label, accent, icon| {
                                super::row_helpers::meta_pill(label, accent, icon, true, c)
                            };
                            h.child(pill(store_name(game.runner()), None, None))
                                .child(pill(
                                    installed_label,
                                    state.installed.then_some(c.green),
                                    None,
                                ))
                                .child(pill(playtime, None, None))
                                .when_some(ach_badge, |h, (label, accent)| {
                                    h.child(pill(
                                        label,
                                        accent,
                                        Some((
                                            IconName::Trophy,
                                            accent.unwrap_or(c.muted_foreground),
                                        )),
                                    ))
                                })
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_base()
                        .font_semibold()
                        .text_color(c.foreground.opacity(0.65))
                        .child(t_args(
                            "bigpicture.library.position",
                            &[
                                ("position", (ix + 1).to_string().as_str()),
                                ("total", len.to_string().as_str()),
                            ],
                        )),
                )
            });

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .id("bp-chips")
                    .role(Role::Toolbar)
                    .h(rems(CHIPS))
                    .flex_shrink_0()
                    .px(rems(m.gutter))
                    .gap_2p5()
                    .items_center()
                    .overflow_hidden()
                    .children(chips),
            )
            .child(header)
            .child(
                div()
                    .id("bp-grid")
                    .role(Role::Grid)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .map(|d| {
                        if len == 0 {
                            d.child(
                                div()
                                    .px(rems(m.gutter))
                                    .pt_6()
                                    .text_xl()
                                    .text_color(c.foreground.opacity(0.7))
                                    .child(t("bigpicture.library.empty")),
                            )
                        } else {
                            d.child(spring_scroll_y(
                                super::home::SCROLL_SPRING,
                                "bp-grid-scroll",
                                start as f32,
                                move |v| (first as f32 - v) * row_h,
                                v_flex()
                                    .absolute()
                                    .left(rems(m.gutter - (m.grid_slot() - m.grid_tile) / 2.0))
                                    .right_0()
                                    .children(grid_rows),
                            ))
                        }
                    }),
            )
            .into_any_element()
    }
}
