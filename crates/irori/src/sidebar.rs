//! The sidebar: the main destinations, the saved library views and pinned
//! categories, recently played games, the management pages and the way into
//! Big Picture.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div,
    rems,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_services::CategoryRef;
use irori_ui::art::LruImageCache;
use irori_ui::components::art_img;
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette, caption};

/// Windows narrower than this (in rem; 1088 px at the default text size)
/// collapse the sidebar so the page keeps room for its content.
pub(crate) const NARROW_WINDOW_REM: f32 = 68.;
/// Width of the expanded and collapsed sidebar (247.5 px at the 18 px desktop base).
pub(crate) const WIDTH_REM: f32 = 13.75;
pub(crate) const COLLAPSED_REM: f32 = 4.25;
/// How many recently played games are listed.
const RECENT_GAMES: usize = 5;

/// Routes that carry their own inner navigation rail and therefore collapse the
/// outer main sidebar to a slim icon rail to avoid double sidebars.
pub(crate) fn route_has_inner_nav(route: &Route) -> bool {
    matches!(
        route,
        Route::Stores
            | Route::Settings(_)
            | Route::GameSettings(..)
            | Route::WineManager
            | Route::Emulators
    )
}

/// One destination of the sidebar.
pub(crate) struct NavItem {
    pub id: &'static str,
    pub label: SharedString,
    pub icon: IconName,
    pub route: Route,
    pub active: bool,
    /// Shown after the label, such as a count.
    pub suffix: Option<AnyElement>,
}

fn route_shortcut(route: &Route) -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        match route {
            Route::Library => Some("⌘1"),
            Route::Downloads => Some("⌘2"),
            Route::Stores => Some("⌘3"),
            Route::Stats => Some("⌘4"),
            Route::Settings(_) => Some("⌘,"),
            _ => None,
        }
    } else {
        match route {
            Route::Library => Some("Ctrl+1"),
            Route::Downloads => Some("Ctrl+2"),
            Route::Stores => Some("Ctrl+3"),
            Route::Stats => Some("Ctrl+4"),
            Route::Settings(_) => Some("Ctrl+,"),
            _ => None,
        }
    }
}

/// A destination row. The active one carries a translucent capsule fill;
/// the others stay quiet until pointed at.
pub(crate) fn nav_item(item: NavItem, collapsed: bool, cx: &App) -> AnyElement {
    let NavItem {
        id,
        label,
        icon,
        route,
        active,
        suffix,
    } = item;
    let theme = cx.theme();
    let primary = theme.primary;
    let palette = SidebarPalette::new(cx);
    let (fg, icon_color) = if active {
        (palette.selected_text, palette.selected_icon)
    } else {
        (palette.text, palette.icon)
    };
    let active_bg = primary.opacity(if theme.mode.is_dark() { 0.15 } else { 0.13 });
    let active_border = primary.opacity(if theme.mode.is_dark() { 0.42 } else { 0.36 });
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let hover_fg = palette.selected_text;
    let tooltip = label.clone();
    let shortcut = route_shortcut(&route);
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .relative()
        .h(rems(2.3))
        .px_3()
        .gap_2p5()
        .rounded_full()
        .border_1()
        .text_color(fg)
        .when(collapsed, |d| d.justify_center().px_0())
        .when(active, |d| {
            d.bg(active_bg).border_color(active_border).font_semibold()
        })
        .when(!active, |d| {
            d.border_color(gpui_kit::transparent_black())
                .font_medium()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        })
        .cursor_pointer()
        .child(Icon::new(icon).text_color(icon_color))
        .when(!collapsed, |d| {
            d.child(div().flex_1().min_w_0().truncate().child(label))
                .children(suffix)
        })
        .when(collapsed, |d| {
            d.tooltip(move |window, cx| match shortcut {
                Some(kbd) => irori_ui::tooltip::with_kbd(tooltip.clone(), kbd, window, cx),
                None => irori_ui::tooltip::plain(tooltip.clone(), window, cx),
            })
        })
        .on_click(move |_, _, cx| nav::navigate(route.clone(), cx))
        .into_any_element()
}

/// Recently played games, newest first: Irori's own history, or the recorded
/// playtime when that is empty (such as right after importing from Heroic).
pub(crate) fn recent_games(cx: &App) -> Vec<Arc<GameInfo>> {
    let library = models(cx).library.read(cx);
    let user = &library.user;
    user.recent_keys()
        .iter()
        .filter(|k| !user.hidden.contains(*k))
        .filter_map(|k| {
            let (runner, app) = k.split_once(':')?;
            library
                .snapshot
                .get(&GameId::new(Runner::from_id(runner)?, app))
                .cloned()
        })
        .take(RECENT_GAMES)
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
}

fn build_recent_cache(cx: &App) -> Vec<CachedRecentRow> {
    recent_games(cx)
        .into_iter()
        .map(|game| {
            let id = Arc::new(game.id());
            let key = id.key();
            CachedRecentRow {
                game,
                id,
                row_id: SharedString::from(format!("recent:{key}")),
                group_name: SharedString::from(format!("recent-row-{key}")),
                play_btn_id: SharedString::from(format!("recent-play:{key}")),
            }
        })
        .collect()
}

/// The "Recent" list, a view of its own so cover art arriving redraws only it.
pub(crate) struct RecentGames {
    images: Entity<LruImageCache>,
    cached: Vec<CachedRecentRow>,
    _subscriptions: Vec<Subscription>,
}

impl RecentGames {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let cached = build_recent_cache(cx);
        Self {
            images: LruImageCache::new(RECENT_GAMES * 2, cx),
            cached,
            _subscriptions: vec![
                cx.observe(&m.library, |this, _, cx| {
                    this.cached = build_recent_cache(cx);
                    cx.notify();
                }),
                cx.observe(&m.settings, |this, _, cx| {
                    this.cached = build_recent_cache(cx);
                    cx.notify();
                }),
                cx.observe(&irori_ui::art::art_store(cx), |_, _, cx| cx.notify()),
                cx.observe(&navigator(cx), |_, _, cx| cx.notify()),
            ],
        }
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

impl Render for RecentGames {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !models(cx).settings.read(cx).app.ui.sidebar_recent_games {
            return v_flex();
        }
        let current = navigator(cx).read(cx).current().clone();
        let thumb_width = irori_ui::components::physical_width(rems(2.), window);
        let theme = cx.theme();
        let palette = SidebarPalette::new(cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let active_bg = palette.highlight;
        let muted_bg = theme.muted;
        let primary = theme.primary;
        let primary_fg = theme.primary_foreground;
        let (active_fg, fg) = (palette.selected_text, palette.text);
        let viewer_mode = irori_ui::models::viewer_mode(cx);
        let rows: Vec<AnyElement> = self
            .cached
            .iter()
            .map(|entry| {
                let game = &entry.game;
                let id = Arc::clone(&entry.id);
                let menu_id = Arc::clone(&entry.id);
                let menu_images = self.images.clone();
                let play_id = Arc::clone(&entry.id);
                let can_play = game.is_installed && !viewer_mode;
                let active = matches!(&current, Route::Game(g) if g == id.as_ref());
                let thumb = game
                    .cover_art()
                    .and_then(|url| art_img(url, thumb_width, false, cx));
                let group_name = entry.group_name.clone();
                h_flex()
                    .id(ElementId::Name(entry.row_id.clone()))
                    .group(group_name.clone())
                    .keyboard_focusable(cx)
                    .h(rems(2.65))
                    .px_2()
                    .gap_2p5()
                    .rounded(rems(0.72))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(if active { active_fg } else { fg })
                    .when(active, |d| d.bg(active_bg).font_semibold())
                    .when(!active, |d| {
                        d.hover(move |s| s.bg(hover_bg).text_color(active_fg))
                    })
                    .child(
                        div()
                            .w(rems(1.55))
                            .h(rems(1.95))
                            .flex_shrink_0()
                            .rounded(rems(0.35))
                            .overflow_hidden()
                            .border_1()
                            .border_color(irori_ui::surface::hairline_color(cx))
                            .bg(muted_bg)
                            .when_some(thumb, |d, img| {
                                d.child(
                                    img.image_cache(&self.images)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(game.title.clone()),
                    )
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
                                .bg(primary.opacity(0.16))
                                .text_color(primary)
                                .opacity(0.)
                                .group_hover(group_name, |s| s.opacity(1.))
                                .hover(move |s| s.bg(primary).text_color(primary_fg))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    irori_ui::hooks::play_game((*play_id).clone(), window, cx);
                                })
                                .child(Icon::new(IconName::Play).xsmall()),
                        )
                    })
                    .on_click(move |_, _, cx| nav::navigate(Route::Game((*id).clone()), cx))
                    // Concise Steam-style context menu for Recent sidebar rows.
                    .context_menu(move |menu, window, cx| {
                        irori_game::recent_game_menu(
                            menu,
                            &menu_id,
                            menu_images.clone(),
                            window,
                            cx,
                        )
                    })
                    .into_any_element()
            })
            .collect();
        v_flex().w_full().gap_0p5().when(!rows.is_empty(), |d| {
            let hide_tip = t("shell.nav.hide_recent");
            d.child(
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
                    .child(caption(t("shell.nav.recent"), cx).text_color(palette.caption))
                    .child(
                        div()
                            .flex_none()
                            .opacity(0.)
                            .group_hover("sidebar-recent-hdr", |s| s.opacity(1.))
                            .child(
                                Button::new("sidebar-hide-recent")
                                    .xsmall()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::EyeOff)
                                    .accessibility_label(hide_tip.clone())
                                    .tooltip(hide_tip)
                                    .on_click(|_, _, cx| hide_recent_in_sidebar(cx)),
                            ),
                    )
                    .context_menu(|menu, _, _| {
                        menu.item(
                            PopupMenuItem::new(t("shell.nav.hide_recent"))
                                .icon(Icon::new(IconName::EyeOff))
                                .on_click(|_, _, cx| hide_recent_in_sidebar(cx)),
                        )
                    }),
            )
            .children(rows)
        })
    }
}

/// Cached pinned category row metadata so route switches avoid rescanning
/// `category_list` and reformatting element IDs on every render.
struct CachedPinnedCategory {
    category: CategoryRef,
    id: SharedString,
    name: SharedString,
    glyph: IconName,
    colour: Option<String>,
}

fn build_pinned_cache(cx: &App) -> Vec<CachedPinnedCategory> {
    irori_library::category_list(cx)
        .into_iter()
        .filter(|entry| entry.pinned)
        .map(|entry| {
            let id: SharedString = match &entry.category {
                CategoryRef::Manual(name) => format!("pinned-category:{name}").into(),
                CategoryRef::Smart(id) => format!("pinned-smart-category:{id}").into(),
            };
            let glyph = irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref());
            CachedPinnedCategory {
                category: entry.category,
                id,
                name: SharedString::from(entry.name),
                glyph,
                colour: entry.colour,
            }
        })
        .collect()
}

/// The pinned categories, one click from anywhere. Hides itself when no
/// category is pinned. A view of its own so pinning, renaming or recolouring
/// categories redraws only it.
pub(crate) struct SavedViewsNav {
    /// Following the library's criteria, once a library view exists, to
    /// mark the category it shows.
    filters: Option<Subscription>,
    cached: Vec<CachedPinnedCategory>,
    _subscriptions: Vec<Subscription>,
}

impl SavedViewsNav {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let library = models(cx).library.clone();
        let cached = build_pinned_cache(cx);
        Self {
            filters: None,
            cached,
            _subscriptions: vec![
                // Categories pinned, renamed or recoloured.
                cx.observe(&library, |this, _, cx| {
                    this.cached = build_pinned_cache(cx);
                    cx.notify();
                }),
                cx.observe(&navigator(cx), |_, _, cx| cx.notify()),
            ],
        }
    }
}

impl Render for SavedViewsNav {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.filters.is_none()
            && let Some(filters) = irori_library::active_filters(cx)
        {
            self.filters = Some(cx.observe(&filters, |_, _, cx| cx.notify()));
        }
        let on_library = *navigator(cx).read(cx).current() == Route::Library;
        let theme = cx.theme();
        let palette = SidebarPalette::new(cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let (active_fg, fg) = (palette.selected_text, palette.text);
        let primary = theme.primary;
        let sidebar_surfaces =
            irori_ui::glass::chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx);
        let rows: Vec<AnyElement> = self
            .cached
            .iter()
            .map(|entry| {
                let selected =
                    on_library && irori_library::shows_only_category(&entry.category, cx);
                let colour = irori_ui::categories::colour(entry.colour.as_deref(), cx);
                let selector = entry.id.clone();
                let click_category = entry.category.clone();
                let menu_category = entry.category.clone();
                let tone = colour.unwrap_or(primary);
                let row_text_colour = if selected {
                    colour.map_or(active_fg, |c| {
                        irori_ui::style::legible(
                            c,
                            &sidebar_surfaces,
                            irori_ui::style::TEXT_CONTRAST,
                            cx,
                        )
                    })
                } else {
                    fg
                };
                h_flex()
                    .id(ElementId::Name(entry.id.clone()))
                    .debug_selector(move || selector.to_string())
                    .keyboard_focusable(cx)
                    .h(rems(2.2))
                    .px_2()
                    .gap_2()
                    .rounded_full()
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(row_text_colour)
                    .when(selected, |d| {
                        d.bg(tone.opacity(0.16))
                            .border_color(tone.opacity(0.45))
                            .font_semibold()
                    })
                    .when(!selected, |d| {
                        d.border_color(gpui_kit::transparent_black())
                            .hover(move |s| s.bg(hover_bg).text_color(active_fg))
                    })
                    .child(irori_ui::surface::icon_halo(
                        entry.glyph,
                        tone,
                        rems(1.45),
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .on_click(move |_, _, cx| {
                        irori_library::show_category(click_category.clone(), cx)
                    })
                    .context_menu(move |menu, _, cx| {
                        irori_library::pinned_category_menu(menu, &menu_category, cx)
                    })
                    .into_any_element()
            })
            .collect();
        v_flex().w_full().gap_0p5().when(!rows.is_empty(), |d| {
            d.child(
                div()
                    .px_3()
                    .pt_5()
                    .pb_2()
                    .child(caption(t("shell.nav.pinned"), cx).text_color(palette.caption)),
            )
            .children(rows)
        })
    }
}

/// Bottom of the sidebar: the Big Picture entry point.
pub(crate) fn footer(collapsed: bool, cx: &App) -> AnyElement {
    div()
        .mt_2()
        .pt_3()
        .border_t_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(
            h_flex()
                .relative()
                .w_full()
                .child(big_picture_button(collapsed, cx))
                .child(irori_ui::tour::mark(irori_ui::tour::anchors::BIG_PICTURE)),
        )
        .into_any_element()
}

/// The way into Big Picture: a full-width warm-ember frosted button with the controller glyph.
pub(crate) fn big_picture_button(collapsed: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let palette = SidebarPalette::new(cx);
    let primary = theme.primary;
    let fill = gpui_kit::linear_gradient(
        135.,
        gpui_kit::linear_color_stop(primary.opacity(if dark { 0.22 } else { 0.16 }), 0.),
        gpui_kit::linear_color_stop(primary.opacity(if dark { 0.08 } else { 0.06 }), 1.),
    );
    let hover_bg = primary.opacity(if dark { 0.26 } else { 0.20 });
    let border = primary.opacity(if dark { 0.36 } else { 0.32 });
    let hover_border = primary.opacity(0.65);
    let tooltip = t("shell.nav.big_picture_tooltip");
    h_flex()
        .id("big-picture")
        .debug_selector(|| "big-picture".into())
        .keyboard_focusable(cx)
        .w_full()
        .flex_1()
        .min_w_0()
        .h(rems(2.45))
        .px_3()
        .gap_2()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(fill)
        .text_color(palette.selected_text)
        .font_semibold()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(hover_border))
        .when(collapsed, |d| d.px_0())
        .child(
            Icon::new(IconName::Gamepad2)
                .small()
                .text_color(palette.selected_icon),
        )
        .when(!collapsed, |d| {
            d.child(div().min_w_0().truncate().child(t("shell.nav.big_picture")))
        })
        .when(collapsed, |d| {
            d.tooltip(move |window, cx| irori_ui::tooltip::plain(tooltip.clone(), window, cx))
        })
        .on_click(|_, _, cx| nav::navigate(Route::BigPicture, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::route_has_inner_nav;
    use irori_ui::nav::Route;

    #[test]
    fn routes_with_inner_nav_collapse_outer_sidebar() {
        use irori_core::{GameId, Runner};

        assert!(route_has_inner_nav(&Route::Stores));
        assert!(route_has_inner_nav(&Route::Settings("general".into())));
        assert!(route_has_inner_nav(&Route::GameSettings(
            GameId::new(Runner::Steam, "620"),
            "launch".into(),
        )));
        assert!(route_has_inner_nav(&Route::WineManager));
        assert!(route_has_inner_nav(&Route::Emulators));
        assert!(!route_has_inner_nav(&Route::Library));
        assert!(!route_has_inner_nav(&Route::Stats));
        assert!(!route_has_inner_nav(&Route::Downloads));
    }
}
