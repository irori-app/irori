//! Home's Shelves layout: the focused game's title, facts and description,
//! then shelves of covers. The focused shelf rises to just under the title
//! and the focused cover leads its shelf; both glide there on springs.
//!
//! The pieces other layouts share live here too: a game's title block, a
//! shelf's strip of covers and the heading that switches shelves.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, ClickEvent, Context, Div, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::art::physical_art_for_game;
use irori_ui::components::{art_img, logo_with_media, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::rise_in;

use super::glyphs::{active_kind, glyph};
use super::row_helpers::bp_dot;
use super::{BigPictureView, Colors, HomeFocus, uses_shelf_rail};
use crate::layout::home::RAIL_GAP;
use crate::layout::{
    FOCUS_SCALE, Metrics, SHELF_HEADING, TILE_GAP, strip_range, strip_start, strip_tiles,
};
use crate::model::GameState;
use crate::text::{self, status_with_percent, store_name};
use crate::theme::CoverShape;
use crate::view::tile::{Cover, CoverSlot};
use irori_ui::gamepad::GamepadInput;

/// Spring that moves shelves and the grid: critically damped, a little
/// slower than focus feedback so the motion reads as travel.
pub(super) const SCROLL_SPRING: gpui_kit::SpringConfig =
    gpui_kit::SpringConfig::new(400.0, 40.0, 1.0);

pub(super) fn spring_scroll_y(
    id: &'static str,
    target: f32,
    top_fn: impl Fn(f32) -> f32 + 'static,
    inner: Div,
) -> AnyElement {
    inner
        .with_spring(
            id,
            SpringAnimation::new(SCROLL_SPRING).to(target),
            move |el, v: f32| el.top(rems(top_fn(v))),
        )
        .into_any_element()
}
/// Height of the focused game's logo on the Shelves layout, in rem.
const LOGO_H: f32 = 5.0;
/// A logo's widest extent next to its height.
const LOGO_ASPECT: f32 = 6.0;

/// How [`BigPictureView::game_info`] draws a game's title block.
#[derive(Debug, Clone, Copy)]
pub(super) struct InfoStyle {
    /// Size of the title's text, in rem.
    pub(crate) title: f32,
    /// Height of the logo in its place, in rem; 0 for none.
    pub(crate) logo: f32,
    /// Lines of description; 0 for none.
    pub(crate) lines: usize,
    pub(crate) centered: bool,
    /// Widest the title may be, in rem.
    pub(crate) max_w: f32,
}

impl BigPictureView {
    /// Localized `(installed_label, playtime_label)` pair for a game.
    pub(super) fn game_facts_labels(
        game: &GameInfo,
        state: GameState,
        cx: &App,
    ) -> (SharedString, SharedString) {
        let library = models(cx).library.read(cx);
        let minutes = library.playtime_minutes(&game.id());
        let played = minutes > 0 || library.last_played(&game.id()).is_some();
        let playtime = if played {
            t_args(
                "bigpicture.info.played",
                &[("playtime", text::playtime(minutes).as_str())],
            )
        } else {
            t("bigpicture.info.never_played")
        };
        let installed = t(if state.installed {
            "bigpicture.state.installed"
        } else {
            "bigpicture.state.not_installed"
        });
        (installed, playtime)
    }

    /// Translucent bordered capsule pill for game facts on Home and Library headers.
    pub(super) fn meta_pill(
        label: SharedString,
        accent: Option<Hsla>,
        icon: Option<(IconName, Hsla)>,
        small: bool,
        c: Colors,
    ) -> Div {
        let (bg, border, fg) = match accent {
            Some(color) => (
                color.opacity(0.16),
                color.opacity(if small { 0.36 } else { 0.38 }),
                c.foreground,
            ),
            None => (
                c.foreground.opacity(if small { 0.09 } else { 0.1 }),
                c.foreground.opacity(if small { 0.12 } else { 0.14 }),
                c.foreground.opacity(if small { 0.8 } else { 0.88 }),
            ),
        };
        h_flex()
            .flex_shrink_0()
            .px_2p5()
            .py_0p5()
            .when(icon.is_some(), |d| d.gap_1p5().items_center())
            .rounded_full()
            .border_1()
            .bg(bg)
            .border_color(border)
            .text_color(fg)
            .map(|d| if small { d.text_xs() } else { d.text_sm() })
            .font_semibold()
            .when_some(icon, |d, (ic, color)| {
                d.child(Icon::new(ic).xsmall().text_color(color))
            })
            .child(label)
    }

    /// Green live-dot "Playing" capsule pill shared by game headers and cover tiles.
    pub(super) fn playing_badge(
        label: SharedString,
        bg: Hsla,
        border_alpha: f32,
        small: bool,
        green: Hsla,
        fg: Hsla,
    ) -> AnyElement {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(green.opacity(border_alpha))
            .map(|d| if small { d.text_xs() } else { d.text_sm() })
            .font_bold()
            .text_color(fg)
            .child(bp_dot(0.5, green))
            .child(label)
            .into_any_element()
    }

    /// Shelf title row (icon, bold name, muted `· count`) shared by Shelves and Wall.
    pub(super) fn shelf_heading(
        icon: IconName,
        tint: Option<Hsla>,
        title: SharedString,
        count: usize,
        active: bool,
        c: Colors,
    ) -> Div {
        let fg = c.foreground.opacity(if active { 1.0 } else { 0.6 });
        let ic_fg = match tint {
            Some(color) if active => color,
            Some(color) => color.opacity(0.65),
            None => fg,
        };
        h_flex()
            .gap_2()
            .items_center()
            .text_xl()
            .min_w_0()
            .child(Icon::new(icon).small().text_color(ic_fg))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_bold()
                    .text_color(fg)
                    .child(title),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(c.foreground.opacity(if active { 0.7 } else { 0.45 }))
                    .child(SharedString::from(format!("· {count}"))),
            )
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
            return Some(Self::playing_badge(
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
        let logo_w = physical_width(rems(style.logo * LOGO_ASPECT), window);
        let logo = (style.logo > 0.0 && self.hero.as_ref().is_some_and(|h| h.id() == game.id()))
            .then(|| game.art_logo.as_deref().filter(|u| !u.is_empty()))
            .flatten()
            .and_then(|u| art_img(u, logo_w, true, cx));
        let media_w = physical_width(rems(style.logo * 2.0), window);
        let media = logo
            .is_some()
            .then(|| physical_art_for_game(game, media_w, cx))
            .flatten();
        let state = Self::game_state(game, cx);
        let description = (style.lines > 0).then(|| text::description(game)).flatten();
        let (installed_label, playtime) = Self::game_facts_labels(game, state, cx);
        let pill = |label, accent| Self::meta_pill(label, accent, None, false, c);
        let system = game
            .system
            .as_deref()
            .and_then(irori_engines::systems::get)
            .map(|s| SharedString::from(s.name.clone()));
        let meta_row = h_flex()
            .max_w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .flex_wrap()
            .when(style.centered, |d| d.justify_center())
            .child(pill(store_name(game.runner()), None))
            .when_some(system, |d, sys| d.child(pill(sys, None)))
            .child(pill(installed_label, state.installed.then_some(c.green)))
            .child(pill(playtime, None))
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
                    .map(|d| match logo {
                        Some(logo) => d.child(logo_with_media(
                            logo,
                            media,
                            style.logo,
                            style.logo * LOGO_ASPECT,
                            style.centered,
                            Some(&self.image_cache),
                        )),
                        None => d
                            .text_size(rems(style.title))
                            .line_height(rems(style.title * 1.25))
                            .font_extrabold()
                            .line_clamp(1)
                            .when(style.centered, |d| d.text_center())
                            .child(game.title.clone()),
                    }),
            )
            .child(meta_row)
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
        let key = game.as_ref().map(|g| g.id().key()).unwrap_or_default();
        let has_card = self.has_hybrid_card(game.as_deref(), cx);
        let style = InfoStyle {
            title: if m.compact { 2.25 } else { 3.5 },
            logo: if m.compact { 0.0 } else { LOGO_H },
            lines: if m.compact { 0 } else { 2 },
            centered: false,
            max_w: m.width * if has_card { 0.54 } else { 0.7 },
        };
        let info = game
            .as_ref()
            .map(|g| self.game_info(g, style, c, window, cx));
        let block = self.shelves_hero_row(game.as_deref(), info, c, m, cx);
        rise_in(
            SharedString::from(format!("bp-hero-text-{key}")),
            block,
            12.,
        )
    }

    pub(super) fn render_home(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.home_focused();
        let (focus_row, _) = focused.unwrap_or((0, 0));
        let shelf_h = m.shelf();
        let shown = m.shelves_shown();
        let start = strip_start(focus_row, self.rows.len(), shown);
        let range = strip_range(start, self.rows.len(), shown + 1, 1);
        let first = range.start;
        let shape = self.look.theme().covers.shape;
        let shelves: Vec<AnyElement> = range
            .map(|row_ix| self.render_strip(row_ix, focused, m.tile, shape, c, m, window, cx))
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
                        "bp-shelves-scroll",
                        start as f32,
                        move |v| (first as f32 - v) * shelf_h,
                        v_flex().absolute().left_0().right_0().children(shelves),
                    )),
            )
            .into_any_element()
    }

    /// Shared bottom shelf switcher + single-row cover strip used by Spotlight and Cinema.
    pub(super) fn single_shelf_strip(
        &self,
        row: usize,
        focused: Option<(usize, usize)>,
        (strip_h, tile, shape): (f32, f32, CoverShape),
        (c, m): (Colors, Metrics),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .h(rems(strip_h))
            .flex_shrink_0()
            .gap(rems(RAIL_GAP))
            .child(
                self.theater_chrome(
                    div()
                        .px(rems(m.gutter))
                        .child(self.shelf_switcher(row, false, c, cx)),
                    "bp-cinema-switcher-theater",
                    cx,
                ),
            )
            .when(!self.rows.is_empty(), |d| {
                d.child(
                    div().flex_1().min_h_0().overflow_hidden().child(
                        self.render_strip_covers(row, focused, tile, shape, c, m, window, cx),
                    ),
                )
            })
            .into_any_element()
    }

    /// A shelf: its heading over a strip of covers `tile` wide that glides
    /// to keep the focused cover leading.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(super) fn render_strip(
        &self,
        row_ix: usize,
        focused: Option<(usize, usize)>,
        tile: f32,
        shape: CoverShape,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = self.rows[row_ix].kind.clone();
        let is_row = focused.is_some_and(|(r, _)| r == row_ix);
        let height = SHELF_HEADING + tile * shape.ratio() * FOCUS_SCALE + TILE_GAP;
        let count = self.home_games(row_ix).len();
        let user = models(cx).library.read(cx).user.clone();
        v_flex()
            .id(SharedString::from(format!("bp-shelf-{}", kind.id())))
            .role(Role::Group)
            .aria_label(kind.title())
            .w_full()
            .h(rems(height))
            .child(
                self.theater_chrome(
                    Self::shelf_heading(
                        kind.icon(&user),
                        kind.colour(&user, cx),
                        kind.title(),
                        count,
                        is_row,
                        c,
                    )
                    .h(rems(SHELF_HEADING))
                    .px(rems(m.gutter)),
                    SharedString::from(format!("bp-shelf-head-theater-{}", kind.id())),
                    cx,
                ),
            )
            .child(self.render_strip_covers(row_ix, focused, tile, shape, c, m, window, cx))
            .into_any_element()
    }

    /// A shelf's covers in a strip that glides to keep the focused one
    /// leading; only the covers in view and a few beside them are built.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(super) fn render_strip_covers(
        &self,
        row_ix: usize,
        focused: Option<(usize, usize)>,
        tile: f32,
        shape: CoverShape,
        c: Colors,
        m: Metrics,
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
        let (tile, ratio_override) = self.row_cover_dims(row_ix, tile, shape, m, cx);
        let col = self.grid.column(row_ix).min(games.len().saturating_sub(1));
        let slot = tile * FOCUS_SCALE + TILE_GAP;
        let shown = strip_tiles(m.width, m.gutter, tile);
        let start = strip_start(col, games.len(), shown);
        let range = strip_range(start, games.len(), shown, 2);
        let first = range.start;
        let games_focused =
            !(uses_shelf_rail(self.look.layout()) && self.home_focus == HomeFocus::ShelfBar);
        let tiles: Vec<AnyElement> = range
            .map(|ix| {
                let game = games[ix].clone();
                let key = game.id().key();
                self.render_cover(
                    Cover {
                        game,
                        id: SharedString::from(format!("bp-tile-{}-{key}", kind.id())),
                        width: tile,
                        scale: FOCUS_SCALE,
                        shape,
                        ratio_override,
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
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| {
                            let gutter = m.gutter - (slot - tile) / 2.0;
                            el.left(rems(gutter + (first as f32 - v) * slot))
                        },
                    ),
            )
            .into_any_element()
    }

    /// Horizontal strip of Home shelves and user collections with their icons,
    /// accent tints, and game counts. Reached by pressing Up from the games
    /// row, then Left/Right along the rail, and Down/Confirm/Back to return.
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
        let first = row_ix.saturating_sub(2);
        let mut items: Vec<AnyElement> = Vec::new();
        let mut saw_builtin = false;
        let mut divider_added = false;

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

        for (i, row) in self.rows.iter().enumerate().skip(first) {
            if !row.kind.is_collection() {
                saw_builtin = true;
            } else if saw_builtin && !divider_added {
                divider_added = true;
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
            let active = i == row_ix;
            let focused_pill = active && rail_focused;
            let tint = row.kind.colour(&user, cx);
            let count = if active
                && self.active_home_search_row() == Some(i)
                && !self.home_search.query.is_empty()
            {
                self.home_search.games.len()
            } else {
                row.games.len()
            };
            let title = row.kind.title();
            let (bg, border, fg, icon_fg) = if focused_pill {
                (
                    c.foreground,
                    tint.unwrap_or(c.foreground),
                    c.background,
                    c.background,
                )
            } else if active {
                (
                    c.foreground.opacity(0.14),
                    tint.unwrap_or(c.foreground).opacity(0.55),
                    c.foreground,
                    tint.unwrap_or(c.foreground),
                )
            } else {
                (
                    c.foreground.opacity(0.06),
                    c.foreground.opacity(0.08),
                    c.foreground.opacity(0.72),
                    tint.unwrap_or_else(|| c.foreground.opacity(0.65)),
                )
            };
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
                .child(title)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .opacity(if focused_pill { 0.75 } else { 0.6 })
                        .child(count.to_string()),
                )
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
            .when(centered, |d| d.justify_center())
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
