//! Pinned and recently played games in the sidebar, in both expanded and
//! collapsed modes.

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Img, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div, px,
    rems,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_settings_schema::SidebarGameArt;
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtImage, art_image, art_img};
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette, caption};
use irori_ui::theme::UiColors;

/// How many unpinned recently played games are listed.
const RECENT_GAMES: usize = 5;

fn resolve_game(key: &str, library: &irori_ui::models::LibraryModel) -> Option<Arc<GameInfo>> {
    let (runner, app) = key.split_once(':')?;
    library
        .snapshot
        .get(&GameId::new(Runner::from_id(runner)?, app))
        .cloned()
}

/// Recently played games, newest first: merges Irori's launch history with
/// synced store `last_played` timestamps.
pub(crate) fn recent_games(cx: &App) -> Vec<Arc<GameInfo>> {
    let library = models(cx).library.read(cx);
    let user = &library.user;
    user.recent_keys()
        .iter()
        .filter(|k| !user.hidden.contains(*k))
        .filter_map(|k| resolve_game(k, library))
        .take(RECENT_GAMES)
        .collect()
}

/// Explicitly pinned games in user-pinned order (excluding hidden games).
fn pinned_games(cx: &App) -> Vec<Arc<GameInfo>> {
    let library = models(cx).library.read(cx);
    let user = &library.user;
    let mut seen = HashSet::new();
    user.pinned_games
        .iter()
        .filter(|k| !user.hidden.contains(*k))
        .filter_map(|k| resolve_game(k, library))
        .filter(|g| seen.insert(g.id()))
        .collect()
}

/// Cached per-row identifiers for [`RecentGames`] so route and art refreshes
/// avoid recomputing keys and `format!` strings every frame.
struct CachedRecentRow {
    game: Arc<GameInfo>,
    id: Arc<GameId>,
    row_id: SharedString,
    thumb_selector: SharedString,
    group_name: SharedString,
    play_btn_id: SharedString,
    pinned: bool,
}

fn make_row(game: Arc<GameInfo>, pinned: bool) -> CachedRecentRow {
    let id = Arc::new(game.id());
    let key = id.key();
    CachedRecentRow {
        game,
        id,
        row_id: SharedString::from(format!("recent:{key}")),
        thumb_selector: SharedString::from(format!("recent-thumb:{key}")),
        group_name: SharedString::from(format!("recent-row-{key}")),
        play_btn_id: SharedString::from(format!("recent-play:{key}")),
        pinned,
    }
}

fn build_recent_cache(cx: &App) -> (Vec<CachedRecentRow>, bool) {
    let show_recent = models(cx).settings.read(cx).app.ui.sidebar_recent_games;
    let pinned = pinned_games(cx);
    let mut seen: HashSet<GameId> = HashSet::with_capacity(pinned.len() + RECENT_GAMES);
    let mut rows: Vec<CachedRecentRow> = pinned
        .into_iter()
        .filter(|g| seen.insert(g.id()))
        .map(|g| make_row(g, true))
        .collect();
    let mut has_unpinned_recent = false;
    if show_recent {
        for game in recent_games(cx) {
            if seen.insert(game.id()) {
                rows.push(make_row(game, false));
                has_unpinned_recent = true;
            }
        }
    }
    (rows, has_unpinned_recent)
}

/// The sidebar games list (pinned games first, then recent games), a view of
/// its own so cover art arriving redraws only it.
pub(crate) struct RecentGames {
    images: Entity<LruImageCache>,
    cached: Vec<CachedRecentRow>,
    has_unpinned_recent: bool,
    collapsed: bool,
    has_pinned_views_above: bool,
    _subscriptions: Vec<Subscription>,
}

impl RecentGames {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let (cached, has_unpinned_recent) = build_recent_cache(cx);
        let on_change = |this: &mut Self, cx: &mut Context<Self>| {
            let (rows, has_recent) = build_recent_cache(cx);
            this.cached = rows;
            this.has_unpinned_recent = has_recent;
            cx.notify();
        };
        Self {
            images: LruImageCache::new(RECENT_GAMES * 4, cx),
            cached,
            has_unpinned_recent,
            collapsed: false,
            has_pinned_views_above: false,
            _subscriptions: vec![
                cx.observe(&m.library, move |this, _, cx| on_change(this, cx)),
                cx.observe(&m.settings, move |this, _, cx| on_change(this, cx)),
                cx.observe(&irori_ui::art::art_store(cx), |_, _, cx| cx.notify()),
                cx.observe(&navigator(cx), |_, _, cx| cx.notify()),
            ],
        }
    }

    pub(crate) fn set_layout(&mut self, collapsed: bool, has_pinned_views_above: bool) {
        self.collapsed = collapsed;
        self.has_pinned_views_above = has_pinned_views_above;
    }
}

fn hide_recent_in_sidebar(cx: &mut App) {
    let backend = irori_ui::backend(cx);
    cx.background_spawn(async move {
        backend
            .settings
            .update_app(|s| s.ui.sidebar_recent_games = false);
    })
    .detach();
}

fn set_sidebar_game_art(art: SidebarGameArt, cx: &mut App) {
    let backend = irori_ui::backend(cx);
    cx.background_spawn(async move {
        backend.settings.update_app(|s| s.ui.sidebar_game_art = art);
    })
    .detach();
}

/// Preferred icon artwork URL (`(url, keep_alpha)`) for a sidebar game row in
/// [`SidebarGameArt::Icon`] mode (and collapsed [`SidebarGameArt::None`]):
/// custom or store icon -> executable icon -> square art -> cover art.
fn preferred_icon_source(game: &GameInfo) -> Option<(&str, bool)> {
    if let Some(url) = game.art_icon.as_deref().filter(|s| !s.is_empty()) {
        return Some((url, true));
    }
    if let Some(url) = game.program_icon.as_deref().filter(|s| !s.is_empty()) {
        return Some((url, true));
    }
    if let Some(url) = game.art_square.as_deref().filter(|s| !s.is_empty()) {
        return Some((url, false));
    }
    game.cover_art().map(|url| (url, false))
}

/// Load the best available square icon thumbnail for `game`, falling back from
/// `art_icon` -> `program_icon` -> `art_square` -> `cover_art` when an earlier
/// source is missing or fails to decode.
fn sidebar_icon_thumb(game: &GameInfo, width: u32, cx: &mut App) -> Option<(Img, ObjectFit)> {
    let candidates = [
        (
            game.art_icon.as_deref().filter(|s| !s.is_empty()),
            true,
            ObjectFit::Contain,
        ),
        (
            game.program_icon.as_deref().filter(|s| !s.is_empty()),
            true,
            ObjectFit::Contain,
        ),
        (
            game.art_square.as_deref().filter(|s| !s.is_empty()),
            false,
            ObjectFit::Cover,
        ),
        (game.cover_art(), false, ObjectFit::Cover),
    ];
    for (url, keep_alpha, fit) in candidates {
        let Some(url) = url else {
            continue;
        };
        match art_image(url, width, keep_alpha, cx) {
            ArtImage::Ready(img) => return Some((img, fit)),
            ArtImage::Loading => return None,
            ArtImage::Missing => continue,
        }
    }
    None
}

fn append_game_art_submenu(menu: PopupMenu, window: &mut Window, cx: &mut App) -> PopupMenu {
    let current = models(cx).settings.read(cx).app.ui.sidebar_game_art;
    let sub = PopupMenu::build(window, cx, move |sub, _, _| {
        sub.item(
            PopupMenuItem::new(t("shell.nav.game_art_cover"))
                .checked(current == SidebarGameArt::Cover)
                .on_click(|_, _, cx| set_sidebar_game_art(SidebarGameArt::Cover, cx)),
        )
        .item(
            PopupMenuItem::new(t("shell.nav.game_art_icon"))
                .checked(current == SidebarGameArt::Icon)
                .on_click(|_, _, cx| set_sidebar_game_art(SidebarGameArt::Icon, cx)),
        )
        .item(
            PopupMenuItem::new(t("shell.nav.game_art_none"))
                .checked(current == SidebarGameArt::None)
                .on_click(|_, _, cx| set_sidebar_game_art(SidebarGameArt::None, cx)),
        )
    });
    menu.item(PopupMenuItem::submenu(t("shell.nav.game_art"), sub).icon(IconName::Image))
}

/// Floating drag preview while reordering pinned games inside the sidebar.
#[derive(Clone)]
struct DraggedPinnedGame {
    id: GameId,
    title: SharedString,
    art_url: Option<String>,
    keep_alpha: bool,
    square_thumb: bool,
    show_thumb: bool,
    images: Entity<LruImageCache>,
    cursor_offset: Point<Pixels>,
}

impl Render for DraggedPinnedGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thumb_width = irori_ui::components::physical_width(rems(1.5), window);
        let thumb = self.show_thumb.then(|| {
            self.art_url
                .as_deref()
                .and_then(|url| art_img(url, thumb_width, self.keep_alpha, cx))
        });
        let thumb_img = thumb.flatten();
        let has_thumb = thumb_img.is_some();
        let (thumb_w, thumb_h) = if self.square_thumb {
            (rems(1.25), rems(1.25))
        } else {
            (rems(1.15), rems(1.45))
        };
        let fit = if self.keep_alpha {
            ObjectFit::Contain
        } else {
            ObjectFit::Cover
        };
        let theme = cx.theme();
        let primary = theme.primary;
        div().child(
            h_flex()
                .debug_selector(|| "dragged-pinned-game-pill".into())
                .relative()
                .left(self.cursor_offset.x + px(12.))
                .top(self.cursor_offset.y - px(12.))
                .gap_2()
                .when_else(self.show_thumb, |d| d.pl_1p5(), |d| d.pl_3())
                .pr_3()
                .py_1()
                .rounded_full()
                .bg(theme.popover.opacity(0.94))
                .text_color(theme.popover_foreground)
                .border_1()
                .border_color(primary.opacity(0.65))
                .shadow_md()
                .text_xs()
                .font_semibold()
                .items_center()
                .when(self.show_thumb, |d| {
                    d.child(
                        div()
                            .w(thumb_w)
                            .h(thumb_h)
                            .flex_shrink_0()
                            .rounded(rems(0.28))
                            .overflow_hidden()
                            .bg(theme.secondary)
                            .when_some(thumb_img, |d, img| {
                                d.child(img.image_cache(&self.images).size_full().object_fit(fit))
                            })
                            .when(!has_thumb, |d| {
                                d.flex().items_center().justify_center().child(
                                    Icon::new(IconName::Gamepad2).xsmall().text_color(primary),
                                )
                            }),
                    )
                })
                .when(!self.show_thumb, |d| {
                    d.child(
                        div()
                            .size(px(6.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(primary),
                    )
                })
                .child(div().max_w(rems(14.)).truncate().child(self.title.clone())),
        )
    }
}

#[derive(Clone, Copy)]
struct RowStyle {
    collapsed: bool,
    art_mode: SidebarGameArt,
    can_reorder_pinned: bool,
    thumb_width: u32,
    viewer_mode: bool,
    palette: SidebarPalette,
}

fn render_recent_header(palette: SidebarPalette, cx: &App) -> AnyElement {
    let hide_tip = t("shell.nav.hide_recent");
    h_flex()
        .id("sidebar-recent-header")
        .group("sidebar-recent-hdr")
        .w_full()
        .items_center()
        .justify_between()
        .pl_3()
        .pr_1p5()
        .pt_5()
        .pb_2()
        .child(
            caption(t("shell.nav.recent"), cx)
                .whitespace_nowrap()
                .text_color(palette.caption),
        )
        .child(
            div()
                .flex_none()
                .opacity(0.)
                .group_hover("sidebar-recent-hdr", |s| s.opacity(1.))
                .child(
                    Button::new("sidebar-hide-recent")
                        .tab_stop(false)
                        .xsmall()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::EyeOff)
                        .accessibility_label(hide_tip.clone())
                        .tooltip(hide_tip)
                        .on_click(|_, _, cx| hide_recent_in_sidebar(cx)),
                ),
        )
        .context_menu(|menu, window, cx| {
            append_game_art_submenu(menu, window, cx).separator().item(
                PopupMenuItem::new(t("shell.nav.hide_recent"))
                    .icon(Icon::new(IconName::EyeOff))
                    .on_click(|_, _, cx| hide_recent_in_sidebar(cx)),
            )
        })
        .into_any_element()
}

impl RecentGames {
    fn render_thumbnail(
        &self,
        entry: &CachedRecentRow,
        style: RowStyle,
        c: UiColors,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let collapsed = style.collapsed;
        if style.art_mode == SidebarGameArt::None && !collapsed {
            return None;
        }
        let is_cover = style.art_mode == SidebarGameArt::Cover;
        let thumb = if is_cover {
            entry
                .game
                .cover_art()
                .and_then(|url| art_img(url, style.thumb_width, false, cx))
                .map(|img| (img, ObjectFit::Cover))
        } else {
            sidebar_icon_thumb(&entry.game, style.thumb_width, cx)
        };
        let has_thumb = thumb.is_some();
        let (w, h, radius) = match (is_cover, collapsed) {
            (true, true) => (rems(2.55), rems(3.25), rems(0.45)),
            (true, false) => (rems(1.75), rems(2.25), rems(0.38)),
            (false, true) => (rems(2.35), rems(2.35), rems(0.35)),
            (false, false) => (rems(1.5), rems(1.5), rems(0.35)),
        };
        let show_fallback_icon = !has_thumb && (collapsed || !is_cover);
        let fallback_size = if collapsed {
            rems(if is_cover { 1.25 } else { 1.2 })
        } else {
            rems(0.95)
        };
        let thumb_sel = entry.thumb_selector.clone();
        Some(
            div()
                .debug_selector(move || thumb_sel.to_string())
                .relative()
                .w(w)
                .h(h)
                .flex_shrink_0()
                .rounded(radius)
                .overflow_hidden()
                .border_1()
                .border_color(if entry.pinned {
                    c.primary.opacity(0.6)
                } else {
                    c.hairline
                })
                .bg(c.muted_bg)
                .when_some(thumb, |d, (img, fit)| {
                    d.child(img.image_cache(&self.images).size_full().object_fit(fit))
                })
                .when(show_fallback_icon, |d| {
                    d.flex().items_center().justify_center().child(
                        Icon::new(IconName::Gamepad2)
                            .size(fallback_size)
                            .text_color(c.muted),
                    )
                })
                .when(entry.pinned, |d| {
                    let (inset, dot_sz) = if collapsed {
                        (4., 7.)
                    } else if is_cover {
                        (3., 6.)
                    } else {
                        (2., 5.5)
                    };
                    d.child(
                        div()
                            .absolute()
                            .top(px(inset))
                            .right(px(inset))
                            .size(px(dot_sz))
                            .rounded_full()
                            .bg(c.primary),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_row(
        &self,
        entry: &CachedRecentRow,
        current: &Route,
        style: RowStyle,
        cx: &mut App,
    ) -> AnyElement {
        let collapsed = style.collapsed;
        let c = UiColors::of(cx);
        let primary_fg = cx.theme().primary_foreground;
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let (active_bg, active_fg, fg) = (
            style.palette.highlight,
            style.palette.selected_text,
            style.palette.text,
        );
        let game = &entry.game;
        let (id, menu_id, play_id) = (
            Arc::clone(&entry.id),
            Arc::clone(&entry.id),
            Arc::clone(&entry.id),
        );
        let menu_images = self.images.clone();
        let can_play = !collapsed && game.is_installed && !style.viewer_mode;
        let active = super::active_addon_page(cx).is_none()
            && matches!(current, Route::Game(g) if g == id.as_ref());
        let group_name = entry.group_name.clone();
        let selector = entry.row_id.clone();
        let tooltip = SharedString::from(game.title.clone());
        let thumbnail = self.render_thumbnail(entry, style, c, cx);
        let text_only_expanded = !collapsed && style.art_mode == SidebarGameArt::None;
        let row_h = match (style.art_mode, collapsed) {
            (SidebarGameArt::Cover, true) => rems(3.6),
            (SidebarGameArt::Cover, false) => rems(2.85),
            (SidebarGameArt::Icon | SidebarGameArt::None, true) => rems(2.85),
            (SidebarGameArt::Icon, false) => rems(2.35),
            (SidebarGameArt::None, false) => rems(2.15),
        };
        let can_reorder = entry.pinned && style.can_reorder_pinned;
        h_flex()
            .id(ElementId::Name(entry.row_id.clone()))
            .debug_selector(move || selector.to_string())
            .group(group_name.clone())
            .keyboard_focusable(cx)
            .h(row_h)
            .border_1()
            .when_else(
                collapsed,
                |d| d.justify_center().px_0(),
                |d| {
                    if text_only_expanded {
                        d.px_2p5().gap_2()
                    } else if style.art_mode == SidebarGameArt::Icon {
                        d.px_2().gap_2()
                    } else {
                        d.px_2().gap_2p5()
                    }
                },
            )
            .rounded(rems(0.72))
            .cursor_pointer()
            .text_sm()
            .text_color(if active { active_fg } else { fg })
            .when(active, |d| {
                d.bg(active_bg)
                    .border_color(if collapsed {
                        c.primary.opacity(0.45)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .font_semibold()
            })
            .when(!active, |d| {
                d.border_color(gpui_kit::transparent_black())
                    .hover(move |s| s.bg(hover_bg).text_color(active_fg))
            })
            .when(can_reorder, |d| {
                let (art_url, keep_alpha) = if style.art_mode == SidebarGameArt::Cover {
                    (game.cover_art().map(str::to_owned), false)
                } else {
                    preferred_icon_source(game)
                        .map(|(url, alpha)| (Some(url.to_owned()), alpha))
                        .unwrap_or((None, false))
                };
                let dragged = DraggedPinnedGame {
                    id: (*entry.id).clone(),
                    title: SharedString::from(game.title.clone()),
                    art_url,
                    keep_alpha,
                    square_thumb: style.art_mode != SidebarGameArt::Cover,
                    show_thumb: !text_only_expanded,
                    images: self.images.clone(),
                    cursor_offset: Point::default(),
                };
                let can_drop_id = Arc::clone(&entry.id);
                let drop_target_id = Arc::clone(&entry.id);
                d.on_drag(dragged, |d, cursor_offset, _, cx| {
                    let mut preview = d.clone();
                    preview.cursor_offset = cursor_offset;
                    cx.new(|_| preview)
                })
                .can_drop(move |value, _, _| {
                    value
                        .downcast_ref::<DraggedPinnedGame>()
                        .is_some_and(|dragged| dragged.id != *can_drop_id)
                })
                .drag_over::<DraggedPinnedGame>(move |style, _, _, cx| {
                    style
                        .bg(cx.theme().drop_target)
                        .border_color(c.primary.opacity(0.65))
                })
                .on_drop(move |dragged: &DraggedPinnedGame, _, cx| {
                    irori_library::move_pinned_game(&dragged.id, &drop_target_id, cx);
                })
            })
            .children(thumbnail)
            .when(text_only_expanded && entry.pinned, |d| {
                d.child(
                    div()
                        .size(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(c.primary),
                )
            })
            .when(!collapsed, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .truncate()
                        .child(game.title.clone()),
                )
            })
            .when(collapsed, |d| {
                d.tooltip(move |window, cx| irori_ui::tooltip::plain(tooltip.clone(), window, cx))
            })
            .when(can_play, |d| {
                d.child(
                    div()
                        .id(ElementId::Name(entry.play_btn_id.clone()))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(rems(1.55))
                        .rounded_full()
                        .bg(c.primary.opacity(0.16))
                        .text_color(c.primary)
                        .opacity(0.)
                        .group_hover(group_name, |s| s.opacity(1.))
                        .hover(move |s| s.bg(c.primary).text_color(primary_fg))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            irori_ui::hooks::play_game((*play_id).clone(), window, cx);
                        })
                        .child(Icon::new(IconName::Play).xsmall()),
                )
            })
            .on_click(move |_, _, cx| {
                super::clear_active_addon_page(cx);
                nav::navigate(Route::Game((*id).clone()), cx);
            })
            .context_menu(move |menu, window, cx| {
                irori_game::recent_game_menu(menu, &menu_id, menu_images.clone(), window, cx)
            })
            .into_any_element()
    }
}

impl Render for RecentGames {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cached.is_empty() {
            return v_flex();
        }
        let collapsed = self.collapsed;
        let (show_recent, art_mode) = {
            let ui = &models(cx).settings.read(cx).app.ui;
            (ui.sidebar_recent_games, ui.sidebar_game_art)
        };
        let show_recent_header = self.has_unpinned_recent && show_recent;
        let current = navigator(cx).read(cx).current().clone();
        let palette = SidebarPalette::new(cx);
        let style = RowStyle {
            collapsed,
            art_mode,
            can_reorder_pinned: self.cached.iter().filter(|r| r.pinned).count() > 1,
            thumb_width: irori_ui::components::physical_width(
                rems(if collapsed { 2.75 } else { 2.25 }),
                window,
            ),
            viewer_mode: irori_ui::models::viewer_mode(cx),
            palette,
        };
        let rows: Vec<AnyElement> = self
            .cached
            .iter()
            .map(|entry| self.render_row(entry, &current, style, cx))
            .collect();
        let has_pinned_views_above = self.has_pinned_views_above;

        v_flex()
            .w_full()
            .when_else(collapsed, |d| d.gap_1(), |d| d.gap_0p5())
            .when_else(
                collapsed,
                |d| d.child(super::collapsed_divider(cx)),
                |d| {
                    if show_recent_header {
                        d.child(render_recent_header(palette, cx))
                    } else if has_pinned_views_above {
                        d.child(
                            div()
                                .h(px(1.))
                                .mx_3()
                                .my_2()
                                .flex_shrink_0()
                                .bg(irori_ui::surface::hairline_color(cx)),
                        )
                    } else {
                        d.child(
                            div()
                                .h(px(1.))
                                .mx_3()
                                .mt_3()
                                .flex_shrink_0()
                                .bg(irori_ui::surface::hairline_color(cx)),
                        )
                        .child(
                            div()
                                .id("sidebar-pinned-games-header")
                                .px_3()
                                .pt_3()
                                .pb_2()
                                .child(
                                    caption(t("shell.nav.pinned"), cx)
                                        .whitespace_nowrap()
                                        .text_color(palette.caption),
                                )
                                .context_menu(|menu, window, cx| {
                                    append_game_art_submenu(menu, window, cx)
                                }),
                        )
                    }
                },
            )
            .children(rows)
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn preferred_icon_source_prefers_icon_then_program_icon_then_square_then_cover() {
        let mut game = GameInfo {
            art_icon: Some("https://cdn.example/icon.png".into()),
            program_icon: Some("file:///tmp/exe.png".into()),
            art_square: Some("https://cdn.example/square.jpg".into()),
            art_cover: Some("https://cdn.example/cover.jpg".into()),
            ..Default::default()
        };
        assert_eq!(
            preferred_icon_source(&game),
            Some(("https://cdn.example/icon.png", true))
        );

        game.art_icon = Some(String::new());
        assert_eq!(
            preferred_icon_source(&game),
            Some(("file:///tmp/exe.png", true))
        );

        game.program_icon = None;
        assert_eq!(
            preferred_icon_source(&game),
            Some(("https://cdn.example/square.jpg", false))
        );

        game.art_square = None;
        assert_eq!(
            preferred_icon_source(&game),
            Some(("https://cdn.example/cover.jpg", false))
        );

        game.art_cover = None;
        assert_eq!(preferred_icon_source(&game), None);
    }
}
