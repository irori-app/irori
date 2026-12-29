//! Home's Shelves layout: the focused game's title, facts and description,
//! then shelves of covers. The focused shelf rises to just under the title
//! and the focused cover leads its shelf; both glide there on springs.
//!
//! The pieces other layouts share live here too: a game's title block, a
//! shelf's strip of covers and the heading that switches shelves.

use irori_ui_bigpicture::composition;
use std::sync::Arc;

use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core::GameInfo;
use irori_ui::art::physical_art_for_game;
use irori_ui::components::{
    ArtImage, art_logo_aspect, art_logo_image, logo_with_media, physical_width,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::home::RAIL_GAP;
use crate::layout::{FOCUS_SCALE, Metrics, SHELF_HEADING, TILE_GAP, strip_range, strip_start};
use crate::model::GameState;
use crate::text::{self, status_with_percent, store_name};
use crate::theme::CoverShape;

/// Spring that moves shelves and the grid: critically damped, a little
/// slower than focus feedback so the motion reads as travel.
pub(super) const SCROLL_SPRING: gpui_kit::SpringConfig =
    gpui_kit::SpringConfig::new(1024.0, 64.0, 1.0);

pub(super) use irori_ui_bigpicture::composition::spring_scroll_y;
/// Height of the focused game's logo on the Shelves layout, in rem.
const LOGO_H: f32 = 5.0;

pub(super) use super::look::InfoStyle;

impl BigPictureView {
    pub(super) fn step_home_shelf(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows.len() <= 1 {
            return;
        }
        self.clear_home_search(window, cx);
        let lens = self.lens();
        let cur_row = self.grid.focused(&lens).map_or(0, |(r, _)| r);
        let len = lens.len() as isize;
        let Some(next_row) = (1..len)
            .map(|step| (cur_row as isize + step * delta).rem_euclid(len) as usize)
            .find(|&row| lens.get(row).is_some_and(|&n| n > 0))
        else {
            return;
        };
        let col = self.grid.column(next_row);
        self.grid.set(next_row, col, &lens);
        self.home_focus = HomeFocus::Games;
        self.emit_cue(crate::nav_sound::Cue::Tab, cx);
        self.after_focus_change(cx);
    }

    pub(super) fn select_shelf(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_home_search(window, cx);
        let lens = self.lens();
        let col = self.grid.column(row);
        self.grid.set(row, col, &lens);
        self.home_focus = HomeFocus::Games;
        self.after_focus_change(cx);
        self.focus.focus(window, cx);
    }

    pub(super) fn home_osk_height(&self, m: Metrics) -> f32 {
        if self.home_search.osk.is_some() {
            super::osk::dock_height(m)
        } else {
            0.0
        }
    }

    /// "Steam · Installed · 3 h 12 min played", the facts under a title;
    /// without the store where a caption above already names it.
    pub(super) fn meta_line(
        game: &GameInfo,
        state: GameState,
        with_store: bool,
        cx: &App,
    ) -> SharedString {
        let (installed, playtime) = Self::game_facts_labels(game, state, cx);
        let mut parts: Vec<SharedString> = Vec::with_capacity(4);
        if with_store {
            parts.push(store_name(game.runner()));
        }
        if let Some(system) = game.system.as_deref().and_then(irori_engines::systems::get) {
            parts.push(system.name.clone().into());
        }
        parts.extend([installed, playtime]);
        parts.join(" · ").into()
    }

    /// Live "Playing" label, including elapsed session time once at least one
    /// minute has passed.
    pub(super) fn live_playing_label(id: &irori_core::GameId, cx: &App) -> SharedString {
        let base = t("bigpicture.badge.playing");
        match irori_ui::backend(cx).playing_for(id) {
            Some(dur) if dur.as_secs() >= 60 => {
                format!("{base} · {}", text::playtime(dur.as_secs() / 60)).into()
            }
            _ => base,
        }
    }

    /// A pill for what is happening to the game now (playing, installing,
    /// an update waiting), if anything.
    pub(super) fn status_pill(game: &GameInfo, state: GameState, cx: &App) -> Option<AnyElement> {
        if state.playing {
            let theme = cx.theme();
            let live_label = Self::live_playing_label(&game.id(), cx);
            return Some(super::row_helpers::playing_badge(
                live_label,
                theme.green.opacity(0.20),
                0.68,
                false,
                theme.green,
                theme.foreground,
            ));
        }
        if let Some(kind) = state.busy {
            let pct = models(cx)
                .statuses
                .read(cx)
                .get(&game.id())
                .and_then(|s| s.progress)
                .and_then(|p| p.percent);
            return Some(
                Tag::info()
                    .child(status_with_percent(kind, pct))
                    .into_any_element(),
            );
        }
        state.has_update.then(|| {
            Tag::warning()
                .child(t("bigpicture.state.update_available"))
                .into_any_element()
        })
    }

    /// A game's title (its logo once the backdrop has caught up with the
    /// focus, so scrolling past covers fetches no logo for each), facts,
    /// status and description, drawn as `style` says.
    pub(super) fn game_info(
        &self,
        game: &Arc<GameInfo>,
        style: InfoStyle,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let logo_url = (style.logo > 0.0)
            .then(|| game.art_logo.as_deref().filter(|u| !u.is_empty()))
            .flatten();
        let (logo_h, logo_max_w) = super::look::logo_box_size(
            style.logo,
            style.max_w,
            logo_url.and_then(|u| art_logo_aspect(u, cx)),
        );
        let allow_fetch = self.hero.as_ref().is_some_and(|h| h.id() == game.id());
        let logo_state = logo_url.map_or(ArtImage::Missing, |u| {
            let logo_w = physical_width(rems(logo_max_w), window);
            art_logo_image(u, logo_w, allow_fetch, cx)
        });
        let tiles = self.look.layout() == crate::layout::HomeLayout::Tiles;
        let title_size = if game.title.chars().nth(30).is_some() {
            style.title * 0.78
        } else {
            style.title
        };
        let media = matches!(logo_state, ArtImage::Ready(_))
            .then(|| physical_art_for_game(game, physical_width(rems(logo_h * 2.0), window), cx))
            .flatten();
        let state = Self::game_state(game, cx);
        // Reuse the cleaned synopsis while a spring redraws. Keep one game,
        // invalidating even metadata edits that leave its public ID unchanged.
        let description = (style.lines > 0)
            .then(|| {
                let make = || {
                    (
                        game.clone(),
                        text::description(game).map(SharedString::from),
                    )
                };
                let slot = window.use_keyed_state("bp-synopsis", cx, |_, _| make());
                if !Arc::ptr_eq(&slot.read(cx).0, game) {
                    slot.update(cx, |data, _| *data = make());
                }
                slot.read(cx).1.clone()
            })
            .flatten();
        // One line for stable facts. Reserve the accent for a live status.
        let meta_row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .when(style.centered, |d| d.justify_center())
            .children(
                irori_ui::components::StoreLogo::of_runner(&game.runner())
                    .map(|s| s.icon().small().text_color(c.foreground)),
            )
            .child(
                div()
                    .min_w_0()
                    .when_else(tiles, |d| d.line_clamp(2), |d| d.truncate())
                    .font_medium()
                    .text_base()
                    .text_color(c.foreground.opacity(0.92))
                    .child(Self::meta_line(game, state, true, cx)),
            )
            .when_some(Self::status_pill(game, state, cx), |d, p| {
                d.child(div().flex_shrink_0().child(p))
            });

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .when(style.centered, |d| d.items_center())
            .child(
                div()
                    .id("bp-title")
                    .role(Role::Heading)
                    .aria_label(SharedString::from(game.title.clone()))
                    .max_w(rems(style.max_w))
                    .map(|d| match logo_state {
                        ArtImage::Ready(logo) => d.child(logo_with_media(
                            logo,
                            media,
                            logo_h,
                            logo_max_w,
                            style.centered,
                            Some(&self.image_cache),
                        )),
                        ArtImage::Loading | ArtImage::Missing => d
                            .text_size(rems(title_size))
                            .line_height(rems(title_size * 1.17))
                            .font_extrabold()
                            .line_clamp(if tiles { 3 } else { 1 })
                            .when(style.centered, |d| d.text_center())
                            .child(game.title.clone()),
                    }),
            )
            .child(
                if cx.reduce_motion() || !window.is_window_active() || self.overlay.is_some() {
                    meta_row.into_any_element()
                } else {
                    // Never fade the title or move the action targets while a
                    // key is held. Only supporting facts follow the layout axis.
                    let layout = self.look.layout();
                    use crate::layout::HomeLayout::{Cinema, Compact, Crossbar, Showcase};
                    let (x, y) = match layout {
                        Crossbar => (0.68, 0.),
                        crate::layout::HomeLayout::Tiles => (0., -0.42),
                        Compact => (0., 0.18),
                        Cinema => (0., 0.5),
                        Showcase => (0.44, 0.),
                        crate::layout::HomeLayout::Dock => (0., -0.42),
                        crate::layout::HomeLayout::Shelves => (0.30, 0.12),
                        _ => (0., 0.3),
                    };
                    let id =
                        SharedString::from(format!("bp-facts-{}-{}", layout.id(), game.id().key()));
                    meta_row
                        .with_animation(
                            id,
                            gpui_kit::Animation::new(match layout {
                                Compact | crate::layout::HomeLayout::Tiles => {
                                    irori_ui::motion::QUICK
                                }
                                Cinema | crate::layout::HomeLayout::Dock => {
                                    irori_ui::motion::STANDARD
                                }
                                _ => irori_ui::motion::PANEL,
                            })
                            .with_easing(irori_ui::motion::enter_curve()),
                            move |d, t| {
                                d.relative()
                                    .left(rems(x * (1. - t)))
                                    .top(rems(y * (1. - t)))
                                    .opacity(0.84 + 0.16 * t)
                            },
                        )
                        .into_any_element()
                },
            )
            .when_some(description, |d, text| {
                d.child(
                    div()
                        .max_w(rems(48.))
                        .text_base()
                        .line_clamp(style.lines)
                        .when(style.centered, |d| d.text_center())
                        .text_color(c.foreground.opacity(0.75))
                        .child(text),
                )
            })
    }

    fn render_home_hero(
        &self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let game = self.tab_game().cloned();
        let has_card = self.has_hybrid_card(game.as_deref(), cx);
        let style = InfoStyle {
            title: if m.compact { 2.0 } else { 3.25 },
            logo: if m.compact {
                0.0
            } else {
                LOGO_H.min(m.hero * 0.5)
            },
            lines: if m.hero >= 11. { 2 } else { 0 },
            centered: false,
            max_w: m.width * if has_card { 0.54 } else { 0.7 },
        };
        let info = game
            .as_ref()
            .map(|g| self.game_info(g, style, c, window, cx));
        // Input can repeat faster than a transition. The title must never
        // disappear while the cover and shelf springs catch up.
        self.shelves_hero_row(game.as_deref(), info, c, m, cx)
    }

    pub(super) fn render_home(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut m = m;
        // Leave a real preview of the next shelf instead of cropping the
        // active cover or rebuilding the scene when vertical focus moves.
        if self.rows.len() > 1 {
            m.hero = m.hero.min(if m.compact { 5.5 } else { 11.75 });
            let peek = SHELF_HEADING + if m.compact { 1.8 } else { 4.2 };
            let fit =
                (m.shelves_height() - peek - SHELF_HEADING - TILE_GAP) / (m.ratio * FOCUS_SCALE);
            m.tile = m.tile.min(fit.max(4.));
        }
        let focused = self.home_focused();
        let (focus_row, _) = focused.unwrap_or((0, 0));
        let shelf_h = m.shelf();
        let shown = m.shelves_shown();
        let start = strip_start(focus_row, self.rows.len(), shown);
        let range = strip_range(start, self.rows.len(), shown + 1, 1);
        let first = range.start;
        let shape = self.look.theme().covers.shape;
        let shelves: Vec<AnyElement> = range
            .map(|row_ix| self.render_strip(row_ix, focused, (m.tile, shape), (c, m), window, cx))
            .collect();
        let osk_h = self.home_osk_height(m);
        v_flex()
            .size_full()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .when(osk_h == 0.0, |d| {
                d.child(self.render_home_hero(c, m, window, cx))
            })
            .child(
                div()
                    .id("bp-shelves")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .child(spring_scroll_y(
                        composition::travel(self.look.layout()),
                        "bp-shelves-scroll",
                        start as f32,
                        move |v| (first as f32 - v) * shelf_h,
                        v_flex().absolute().left_0().right_0().children(shelves),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn collection_header(
        &self,
        row: usize,
        m: Metrics,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let n = self.home_games(row).len();
        h_flex()
            .px(rems(m.gutter))
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.shelf_switcher(row, false, c, cx)),
            )
            .when(m.width > 42. && n > 1, |d| {
                d.child(composition::position(self.grid.column(row), n, c))
            })
    }

    pub(super) fn home_preview(&self, w: f32, h: f32, c: Colors, cx: &App) -> Option<AnyElement> {
        if self.home_search.osk.is_some() {
            return None;
        }
        self.hybrid_preview_card(
            &self.tab_game()?.id(),
            w,
            h,
            c.radius_lg,
            c.foreground.opacity(0.16),
            cx,
        )
    }

    /// Shared bottom shelf switcher + single-row cover strip used by Spotlight and Cinema.
    pub(super) fn single_shelf_strip(
        &self,
        row: usize,
        focused: Option<(usize, usize)>,
        (strip_h, tile, shape, ratio_override): (f32, f32, CoverShape, Option<f32>),
        (c, m): (Colors, Metrics),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .h(rems(strip_h))
            .relative()
            .when(
                self.look.layout() == crate::layout::HomeLayout::Cinema,
                |d| d.child(composition::film(c)),
            )
            .flex_shrink_0()
            .gap(rems(RAIL_GAP))
            .child(self.theater_chrome(
                self.collection_header(row, m, c, cx),
                "bp-cinema-switcher-theater",
                cx,
            ))
            .when(!self.rows.is_empty(), |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.render_strip_covers(
                            row,
                            focused,
                            (tile, shape, ratio_override),
                            (c, m),
                            window,
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    /// A shelf: its heading over a strip of covers `tile` wide that glides
    /// to keep the focused cover leading.
    pub(super) fn render_strip(
        &self,
        row_ix: usize,
        focused: Option<(usize, usize)>,
        (tile, shape): (f32, CoverShape),
        (c, m): (Colors, Metrics),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = self.rows[row_ix].kind.clone();
        let height = SHELF_HEADING + tile * shape.ratio() * FOCUS_SCALE + TILE_GAP;
        let count = self.home_games(row_ix).len();
        let user = models(cx).library.read(cx).user.clone();
        v_flex()
            .id(SharedString::from(format!("bp-shelf-{}", kind.id())))
            .relative()
            .child(composition::ledge(
                c,
                m.gutter,
                focused.is_some_and(|(r, _)| r == row_ix),
            ))
            .role(Role::Group)
            .aria_label(kind.title())
            .w_full()
            .h(rems(height))
            .flex_none()
            .opacity(if focused.is_some_and(|(r, _)| r != row_ix) {
                0.62
            } else {
                1.
            })
            .child(
                self.theater_chrome(
                    composition::shelf_heading(
                        kind.icon(&user),
                        kind.colour(&user, cx),
                        kind.title(),
                        count,
                        focused
                            .filter(|(row, _)| *row == row_ix)
                            .map(|(_, col)| col),
                        None,
                        c,
                    )
                    .h(rems(SHELF_HEADING))
                    .px(rems(m.gutter)),
                    SharedString::from(format!("bp-shelf-head-theater-{}", kind.id())),
                    cx,
                ),
            )
            .child(self.render_strip_covers(
                row_ix,
                focused,
                (tile, shape, None),
                (c, m),
                window,
                cx,
            ))
            .into_any_element()
    }
}
