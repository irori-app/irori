//! The Library tab: filter pills (Show, Sort, Install, Search), the focused
//! game's title with metadata pills and its place in the list, and a grid of
//! covers whose focused row leads and glides into place. Only rows near the
//! view are built, so a library of thousands stays cheap.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::home::SCROLL_SPRING;
use super::tile::{Cover, CoverSlot};
use super::{BigPictureView, Colors, LibraryFocus};
use crate::layout::{
    CHIPS, GRID_FOCUS_SCALE, GRID_HEADER, Metrics, TILE_GAP, strip_range, strip_start,
};
use crate::model::{Chip, Show, Sort, StatusFilter};
use crate::text::{self, store_name};

impl BigPictureView {
    fn chip_value(&self, chip: Chip) -> SharedString {
        let filter = &self.library.filter;
        match chip {
            Chip::Show => filter.show.label(),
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
        h_flex()
            .id(chip.id())
            .role(Role::Button)
            .aria_label(aria)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .flex_shrink_0()
            .max_w(rems(22.))
            .min_w_0()
            .when(is_search, |d| d.min_w(rems(13.)))
            .h(rems(2.5))
            .px_3p5()
            .gap_2()
            .items_center()
            .when(is_search, |d| d.justify_between())
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .text_sm()
            .map(|d| {
                if focused {
                    d.bg(c.foreground)
                        .border_color(c.foreground)
                        .text_color(c.background)
                } else if filtered {
                    d.bg(c.primary.opacity(0.16))
                        .border_color(c.primary.opacity(0.45))
                        .text_color(c.foreground)
                        .hover(|s| s.bg(c.primary.opacity(0.24)))
                } else {
                    d.bg(c.foreground.opacity(0.08))
                        .border_color(c.foreground.opacity(0.1))
                        .text_color(c.foreground)
                        .hover(|s| s.bg(c.foreground.opacity(0.14)))
                }
            })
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
                crate::gamepad::set_last_input_source(crate::gamepad::InputSource::Keyboard);
                this.last_input_source = crate::gamepad::InputSource::Keyboard;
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
            .child(
                h_flex()
                    .flex_1()
                    .max_w(rems(42.))
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xl()
                            .child(Input::new(&self.library.search).large().cleanable(true)),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.1))
                    .text_sm()
                    .font_semibold()
                    .text_color(c.foreground.opacity(0.8))
                    .child(match_label),
            )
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
        let shown = m.grid_rows_shown();
        let start = strip_start(ix / cols, rows, shown);
        let range = strip_range(start, rows, shown + 1, 1);
        let first = range.start;
        let row_h = m.grid_row();
        let mut grid_rows = Vec::with_capacity(range.len());
        for row in range {
            let mut tiles = Vec::with_capacity(cols);
            for i in row * cols..((row + 1) * cols).min(len) {
                let game = self.library.games[i].clone();
                let key = game.id().key();
                let cover = Cover {
                    game,
                    id: SharedString::from(format!("bp-grid-{key}")),
                    width: m.grid_tile,
                    scale: GRID_FOCUS_SCALE,
                    shape: self.look.theme().covers.shape,
                    gap: TILE_GAP,
                    focused: in_grid && i == ix && self.overlay.is_none(),
                    slot: CoverSlot::Grid(i),
                };
                tiles.push(self.render_cover(cover, c, window, cx));
            }
            grid_rows.push(h_flex().h(rems(row_h)).items_center().children(tiles));
        }

        let meta_pill = |label: SharedString, accent: Option<Hsla>| {
            div()
                .flex_shrink_0()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .border_1()
                .text_xs()
                .font_semibold()
                .map(|d| match accent {
                    Some(color) => d
                        .bg(color.opacity(0.16))
                        .border_color(color.opacity(0.36))
                        .text_color(c.foreground),
                    None => d
                        .bg(c.foreground.opacity(0.09))
                        .border_color(c.foreground.opacity(0.12))
                        .text_color(c.foreground.opacity(0.8)),
                })
                .child(label)
        };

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
                let lib = models(cx).library.read(cx);
                let minutes = lib.playtime_minutes(&game.id());
                let played = minutes > 0 || lib.last_played(&game.id()).is_some();
                let playtime = if played {
                    t_args(
                        "bigpicture.info.played",
                        &[("playtime", text::playtime(minutes).as_str())],
                    )
                } else {
                    t("bigpicture.info.never_played")
                };
                let installed_label = if state.installed {
                    t("bigpicture.state.installed")
                } else {
                    t("bigpicture.state.not_installed")
                };
                let ach_badge = irori_ui::backend(cx)
                    .cached_achievement_index()
                    .games
                    .get(&game.id().key())
                    .filter(|s| s.total > 0)
                    .map(|s| {
                        let pct = ((s.unlocked as f32 / s.total as f32) * 100.0).round() as u32;
                        let accent = if s.unlocked >= s.total {
                            Some(c.yellow)
                        } else if s.unlocked > 0 {
                            Some(c.primary)
                        } else {
                            None
                        };
                        (
                            SharedString::from(format!("{}/{} · {pct}%", s.unlocked, s.total)),
                            accent,
                        )
                    });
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
                                .text_size(rems(if m.compact { 1.4 } else { 1.75 }))
                                .font_extrabold()
                                .child(game.title.clone()),
                        )
                        .when(!m.compact, |h| {
                            h.child(meta_pill(store_name(game.runner()), None))
                                .child(meta_pill(
                                    installed_label,
                                    state.installed.then_some(c.green),
                                ))
                                .child(meta_pill(playtime, None))
                                .when_some(ach_badge, |h, (label, accent)| {
                                    let icon_color = accent.unwrap_or(c.muted_foreground);
                                    h.child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .px_2p5()
                                            .py_0p5()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded_full()
                                            .border_1()
                                            .text_xs()
                                            .font_semibold()
                                            .map(|d| match accent {
                                                Some(color) => d
                                                    .bg(color.opacity(0.16))
                                                    .border_color(color.opacity(0.36))
                                                    .text_color(c.foreground),
                                                None => d
                                                    .bg(c.foreground.opacity(0.09))
                                                    .border_color(c.foreground.opacity(0.12))
                                                    .text_color(c.foreground.opacity(0.8)),
                                            })
                                            .child(
                                                Icon::new(IconName::Trophy)
                                                    .xsmall()
                                                    .text_color(icon_color),
                                            )
                                            .child(label),
                                    )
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
                            d.child(
                                v_flex()
                                    .absolute()
                                    .left(rems(m.gutter - (m.grid_slot() - m.grid_tile) / 2.0))
                                    .right_0()
                                    .children(grid_rows)
                                    .with_spring(
                                        "bp-grid-scroll",
                                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                                        move |el, v: f32| el.top(rems((first as f32 - v) * row_h)),
                                    ),
                            )
                        }
                    }),
            )
            .into_any_element()
    }
}
