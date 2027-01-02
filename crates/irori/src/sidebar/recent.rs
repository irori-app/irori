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
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div, px,
    rems,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_settings_schema::SidebarGameArt;
use irori_ui::art::LruImageCache;
use irori_ui::components::art_img;
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette, caption};
use irori_ui::theme::UiColors;
use irori_ui_dialogs::library_icon::{card_artwork, list_thumbnail};

/// Capacity of the sidebar thumbnail cache: covers the maximum configurable
/// `max_recent_games` (20) plus pinned games and context-menu art.
const SIDEBAR_IMAGE_CACHE_CAPACITY: usize = 64;

fn max_recent_games(cx: &App) -> usize {
    models(cx).settings.read(cx).app.max_recent_games.max(1) as usize
}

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
    let limit = max_recent_games(cx);
    let library = models(cx).library.read(cx);
    let user = &library.user;
    user.recent_keys()
        .iter()
        .filter(|k| !user.hidden.contains(*k))
        .filter_map(|k| resolve_game(k, library))
        .take(limit)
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
        group_name: SharedString::from(format!("recent-row-{key}")),
        play_btn_id: SharedString::from(format!("recent-play:{key}")),
        pinned,
    }
}

fn build_recent_cache(cx: &App) -> (Vec<CachedRecentRow>, bool) {
    let show_recent = models(cx).settings.read(cx).app.ui.sidebar_recent_games;
    let max_recent = max_recent_games(cx);
    let pinned = pinned_games(cx);
    let mut seen: HashSet<GameId> =
        HashSet::with_capacity(pinned.len() + max_recent.min(SIDEBAR_IMAGE_CACHE_CAPACITY));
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
            images: LruImageCache::new(SIDEBAR_IMAGE_CACHE_CAPACITY, cx),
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

fn artwork_menu(menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let current = models(cx).settings.read(cx).app.ui.sidebar_game_art;
    let sub = PopupMenu::build(window, cx, move |mut sub, _, _| {
        for (value, label) in [
            (SidebarGameArt::Cover, "shell.nav.game_art_cover"),
            (SidebarGameArt::Icon, "shell.nav.game_art_icon"),
        ] {
            sub = sub.item(
                PopupMenuItem::new(t(label))
                    .checked(current == value)
                    .on_click(move |_, _, cx| {
                        let backend = irori_ui::backend(cx);
                        cx.background_spawn(async move {
                            backend
                                .settings
                                .update_app(|s| s.ui.sidebar_game_art = value);
                        })
                        .detach();
                    }),
            );
        }
        sub
    });
    menu.item(PopupMenuItem::submenu(t("shell.nav.game_art"), sub).icon(IconName::Image))
}

/// Floating drag preview while reordering pinned games inside the sidebar.
#[derive(Clone)]
struct DraggedPinnedGame {
    id: GameId,
    title: SharedString,
    game: Arc<GameInfo>,
    icon: bool,
    images: Entity<LruImageCache>,
    cursor_offset: Point<Pixels>,
}

impl Render for DraggedPinnedGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thumb_width = irori_ui::components::physical_width(rems(1.5), window);
        let icon = self
            .icon
            .then(|| list_thumbnail(&self.game, 1.45, 2.1, window, cx));
        let thumb = self
            .game
            .cover_art()
            .filter(|_| !self.icon)
            .and_then(|url| art_img(url, thumb_width, false, cx));
        let has_thumb = thumb.is_some();
        let theme = cx.theme();
        let primary = theme.primary;
        div().image_cache(self.images.clone()).child(
            h_flex()
                .debug_selector(|| "dragged-pinned-game-pill".into())
                .relative()
                .left(self.cursor_offset.x + px(12.))
                .top(self.cursor_offset.y - px(12.))
                .gap_2()
                .pl_1p5()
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
                .children(icon)
                .when(!self.icon, |el| {
                    el.child(
                        div()
                            .w(rems(1.15))
                            .h(rems(1.45))
                            .flex_shrink_0()
                            .rounded(rems(0.28))
                            .overflow_hidden()
                            .bg(theme.secondary)
                            .when_some(thumb, |d, img| {
                                d.child(
                                    img.image_cache(&self.images)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .when(!has_thumb, |d| {
                                d.flex().items_center().justify_center().child(
                                    Icon::new(IconName::Gamepad2).xsmall().text_color(primary),
                                )
                            }),
                    )
                })
                .child(div().max_w(rems(14.)).truncate().child(self.title.clone())),
        )
    }
}

#[derive(Clone, Copy)]
struct RowStyle {
    icon: bool,
    collapsed: bool,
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
            artwork_menu(menu, window, cx).separator().item(
                PopupMenuItem::new(t("shell.nav.hide_recent"))
                    .icon(Icon::new(IconName::EyeOff))
                    .on_click(|_, _, cx| hide_recent_in_sidebar(cx)),
            )
        })
        .into_any_element()
}

impl RecentGames {
    fn thumbnail(
        &self,
        entry: &CachedRecentRow,
        style: RowStyle,
        window: &Window,
        cx: &mut App,
    ) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let collapsed = style.collapsed;
        let game = &entry.game;
        let thumb = game
            .cover_art()
            .filter(|_| !style.icon)
            .and_then(|url| art_img(url, style.thumb_width, false, cx));
        let has_thumb = thumb.is_some();
        div()
            .debug_selector(move || {
                if style.icon {
                    "sidebar-icon".into()
                } else {
                    "sidebar-cover".into()
                }
            })
            .relative()
            .w(rems(if collapsed { 2.55 } else { 1.75 }))
            .h(rems(if collapsed { 3.25 } else { 2.25 }))
            .flex_shrink_0()
            .when_else(
                style.icon,
                |d| {
                    d.flex().justify_center().items_center().child(card_artwork(
                        game,
                        rems(if collapsed { 2.55 } else { 1.75 }),
                        window.rem_size() * 0.4,
                        window,
                        cx,
                    ))
                },
                |d| {
                    d.rounded(rems(if collapsed { 0.45 } else { 0.38 }))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if entry.pinned {
                            c.primary.opacity(0.6)
                        } else {
                            c.hairline
                        })
                        .bg(c.muted_bg)
                        .when_some(thumb, |d, img| {
                            d.child(
                                img.image_cache(&self.images)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        .when(collapsed && !has_thumb, |d| {
                            d.flex().items_center().justify_center().child(
                                Icon::new(IconName::Gamepad2)
                                    .size(rems(1.25))
                                    .text_color(c.muted),
                            )
                        })
                },
            )
            .when(entry.pinned, |d| {
                let (inset, dot_sz) = if collapsed { (4., 7.) } else { (3., 6.) };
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
    }

    fn render_row(
        &self,
        entry: &CachedRecentRow,
        current: &Route,
        style: RowStyle,
        window: &Window,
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
        let cover = self.thumbnail(entry, style, window, cx);
        let can_reorder = entry.pinned && style.can_reorder_pinned;
        h_flex()
            .id(ElementId::Name(entry.row_id.clone()))
            .debug_selector(move || selector.to_string())
            .group(group_name.clone())
            .keyboard_focusable(cx)
            .h(rems(if collapsed { 3.6 } else { 2.85 }))
            .border_1()
            .when_else(
                collapsed,
                |d| d.justify_center().px_0(),
                |d| d.px_2().gap_2p5(),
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
                let dragged = DraggedPinnedGame {
                    id: (*entry.id).clone(),
                    title: SharedString::from(game.title.clone()),
                    game: game.clone(),
                    icon: style.icon,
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
            .child(cover)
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
        let show_recent_header =
            self.has_unpinned_recent && models(cx).settings.read(cx).app.ui.sidebar_recent_games;
        let current = navigator(cx).read(cx).current().clone();
        let palette = SidebarPalette::new(cx);
        let style = RowStyle {
            icon: models(cx).settings.read(cx).app.ui.sidebar_game_art == SidebarGameArt::Icon,
            collapsed,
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
            .map(|entry| self.render_row(entry, &current, style, window, cx))
            .collect();
        let has_pinned_views_above = self.has_pinned_views_above;

        v_flex()
            .image_cache(self.images.clone())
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
                                .id("sidebar-pinned-header")
                                .context_menu(artwork_menu)
                                .px_3()
                                .pt_3()
                                .pb_2()
                                .child(
                                    caption(t("shell.nav.pinned"), cx)
                                        .whitespace_nowrap()
                                        .text_color(palette.caption),
                                ),
                        )
                    }
                },
            )
            .children(rows)
    }
}
