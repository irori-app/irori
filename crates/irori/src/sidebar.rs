//! The sidebar: the main destinations, the saved library views and pinned
//! categories, recently played games, the management pages and the way into
//! Big Picture.

mod pinned;
mod recent;

pub(crate) use pinned::SavedViewsNav;
pub(crate) use recent::{RecentGames, recent_games};

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, SpringConfig, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    rems,
};
use irori_ui::i18n::t;
use irori_ui::nav::{self, Route};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette};
use irori_ui::theme::UiColors;

/// Windows narrower than this (in rem; 1088 px at the default text size)
/// collapse the sidebar so the page keeps room for its content.
pub(crate) const NARROW_WINDOW_REM: f32 = 68.;
/// Width of the expanded and collapsed sidebar (247.5 px at the 18 px desktop base).
pub(crate) const WIDTH_REM: f32 = irori_ui::pack_theme::scenes::Rail::NAVIGATION.default;

pub(crate) fn dock(window: &Window, cx: &App) -> irori_ui::pack_theme::scenes::Dock {
    use irori_settings_schema::settings::widgets::Rail;
    use irori_ui::pack_theme::scenes::Dock;
    use irori_ui::pack_theme::{scene, scenes::Kind};
    match scene::dashboard(cx)
        .as_ref()
        .and_then(|p| p.desk.stage.as_ref())
        .map(|s| s.rail)
    {
        Some(Rail::Compact) => return Dock::Start,
        Some(Rail::Top) => return Dock::Top,
        Some(Rail::Bottom | Rail::Floating) => return Dock::Bottom,
        _ => {}
    }
    scene::desktop("desktop.navigation", cx)
        .and_then(|(s, p)| s.native_style(p, Kind::Links, scene::facts(window)))
        .and_then(|s| s.dock)
        .unwrap_or_default()
}

pub(crate) fn expanded_width(window: &Window, cx: &App) -> f32 {
    let prefs = &irori_ui::models(cx).settings.read(cx).app.ui;
    use irori_ui::pack_theme::{scene, scenes::Kind};
    if let Some(width) = scene::desktop("desktop.navigation", cx).and_then(|(s, p)| {
        let facts = scene::facts(window);
        let style = s.native_style(p, Kind::Links, facts)?;
        (style.width_percent.is_some() || style.min_width.is_some() || style.max_width.is_some())
            .then(|| irori_ui::pack_theme::scenes::Rail::NAVIGATION.width(style, facts.usable_rem))
    }) {
        return width;
    }
    irori_ui::pack_theme::active_layout(prefs, cx)
        .sidebar_rem
        .unwrap_or(WIDTH_REM)
}
pub(crate) const COLLAPSED_REM: f32 = 4.25;
/// Row height and icon size for collapsed sidebar controls (within the 3.0 rem inner rail).
pub(crate) const COLLAPSED_ITEM_H_REM: f32 = 2.75;
pub(crate) const COLLAPSED_ICON_REM: f32 = 1.35;
/// Row height and icon size for expanded sidebar controls.
pub(crate) const EXPANDED_ITEM_H_REM: f32 = 2.45;
pub(crate) const EXPANDED_ICON_REM: f32 = 1.15;
/// Critically damped spring (~170 ms, zero overshoot) for syncing sidebar and
/// title-bar brand-rail width transitions.
pub(crate) const WIDTH_SPRING: SpringConfig = SpringConfig::new(1350.0, 73.5, 1.0);

/// Routes that carry their own inner navigation rail and therefore collapse the
/// outer main sidebar to a slim icon rail to avoid double sidebars.
pub(crate) fn route_has_inner_nav(route: &Route) -> bool {
    matches!(
        route,
        Route::Settings(_) | Route::GameSettings(..) | Route::WineManager | Route::Emulators
    )
}

/// Maximum declarative extension `sidebar_page` entries shown in the sidebar.
pub(crate) const MAX_ADDON_SIDEBAR_PAGES: usize = 6;

#[derive(Default)]
struct ActiveAddonPage(Option<String>);

impl Global for ActiveAddonPage {}

pub(crate) fn active_addon_page(cx: &App) -> Option<String> {
    cx.try_global::<ActiveAddonPage>().and_then(|g| g.0.clone())
}

pub(crate) fn set_active_addon_page(next: Option<String>, cx: &mut App) {
    let cur = active_addon_page(cx);
    if cur == next {
        return;
    }
    cx.set_global(ActiveAddonPage(next));
    cx.refresh_windows();
}

pub(crate) fn clear_active_addon_page(cx: &mut App) {
    set_active_addon_page(None, cx);
}

/// Thin horizontal separator between icon groups in the collapsed sidebar.
pub(super) fn collapsed_divider(cx: &App) -> AnyElement {
    div()
        .h(px(1.))
        .mx_1()
        .my_1()
        .flex_shrink_0()
        .bg(irori_ui::surface::hairline_color(cx))
        .into_any_element()
}

/// Whether a dragged library tab represents an unpinned preset or collection.
pub(crate) fn can_drop_tab_to_pin(value: &dyn std::any::Any, _: &mut Window, cx: &mut App) -> bool {
    value
        .downcast_ref::<irori_library::DraggedTab>()
        .and_then(irori_library::DraggedTab::sidebar_pin)
        .is_some_and(|pin| irori_library::can_pin_sidebar(&pin, cx))
}

/// Whether a dragged game card is not yet pinned to the sidebar.
pub(crate) fn can_drop_game_to_pin(
    value: &dyn std::any::Any,
    _: &mut Window,
    cx: &mut App,
) -> bool {
    value
        .downcast_ref::<irori_library::DraggedGame>()
        .is_some_and(|game| irori_library::can_pin_game(game.id(), cx))
}

/// Whether a dragged library tab or game card represents an unpinned item that
/// can be dropped onto the sidebar to pin it.
pub(crate) fn can_drop_to_pin(
    value: &dyn std::any::Any,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    can_drop_tab_to_pin(value, window, cx) || can_drop_game_to_pin(value, window, cx)
}

/// Pin a library tab (preset or collection) dropped onto the sidebar.
pub(crate) fn on_drop_tab_to_pin(
    dragged: &irori_library::DraggedTab,
    _: &mut Window,
    cx: &mut App,
) {
    if let Some(pin) = dragged.sidebar_pin()
        && irori_library::can_pin_sidebar(&pin, cx)
    {
        irori_library::set_sidebar_pinned(&pin, true, cx);
    }
}

/// Pin an individual game card dropped onto the sidebar.
pub(crate) fn on_drop_game_to_pin(
    dragged: &irori_library::DraggedGame,
    _: &mut Window,
    cx: &mut App,
) {
    if irori_library::can_pin_game(dragged.id(), cx) {
        irori_library::set_game_pinned(dragged.id(), true, cx);
    }
}

fn drop_pin_frame(
    id: &'static str,
    collapsed: bool,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let theme = cx.theme();
    let primary = theme.primary;
    let wash = primary.opacity(if theme.mode.is_dark() { 0.14 } else { 0.11 });
    let pill_bg = theme.popover.opacity(0.95);
    let pill_fg = theme.popover_foreground;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .absolute()
        .inset_0()
        .p_1()
        .invisible()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(0.75))
        .border_2()
        .border_dashed()
        .border_color(primary.opacity(0.8))
        .bg(wash)
        .child(
            h_flex()
                .max_w_full()
                .items_center()
                .justify_center()
                .gap_1p5()
                .when_else(collapsed, |d| d.size(rems(2.6)), |d| d.px_3().py_1p5())
                .rounded_full()
                .border_1()
                .border_color(primary.opacity(0.65))
                .bg(pill_bg)
                .text_color(pill_fg)
                .shadow_md()
                .text_xs()
                .font_semibold()
                .child(
                    Icon::new(IconName::Pin)
                        .when_else(collapsed, |ic| ic.small(), |ic| ic.xsmall())
                        .flex_shrink_0()
                        .text_color(primary),
                )
                .when(!collapsed, |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .truncate()
                            .child(t("shell.nav.drop_to_pin")),
                    )
                }),
        )
}

/// Non-blocking drop cue shown over the sidebar's scrollable middle area while
/// dragging an unpinned library tab anywhere over `#main-sidebar`.
pub(crate) fn drop_tab_overlay(collapsed: bool, cx: &App) -> AnyElement {
    drop_pin_frame("sidebar-drop-pin-overlay", collapsed, cx)
        .can_drop(can_drop_tab_to_pin)
        .drag_over::<irori_library::DraggedTab>(|style, _, _, _| style.visible())
        .group_drag_over::<irori_library::DraggedTab>("main-sidebar", |style| style.visible())
        .into_any_element()
}

/// Non-blocking drop cue shown over the sidebar games / free-space region below
/// pinned collections while dragging an unpinned game card over it, leaving
/// pinned collection rows uncovered so games can be dropped directly onto them.
pub(crate) fn drop_game_overlay(collapsed: bool, cx: &App) -> AnyElement {
    drop_pin_frame("sidebar-drop-game-overlay", collapsed, cx)
        .can_drop(can_drop_game_to_pin)
        .drag_over::<irori_library::DraggedGame>(|style, _, _, _| style.visible())
        .into_any_element()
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

pub(crate) fn route_shortcut(route: &Route) -> Option<&'static str> {
    let (mac, other) = match route {
        Route::Library => ("⌘1", "Ctrl+1"),
        Route::Downloads => ("⌘2", "Ctrl+2"),
        Route::Stores => ("⌘3", "Ctrl+3"),
        #[cfg(feature = "feature-stats")]
        Route::Stats => ("⌘6", "Ctrl+6"),
        Route::Settings(_) => ("⌘,", "Ctrl+,"),
        _ => return None,
    };
    Some(if cfg!(target_os = "macos") {
        mac
    } else {
        other
    })
}

struct NavRowSpec {
    id: SharedString,
    label: SharedString,
    icon: IconName,
    active: bool,
    collapsed: bool,
    shortcut: Option<&'static str>,
    suffix: Option<AnyElement>,
}

fn nav_row(
    spec: NavRowSpec,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let NavRowSpec {
        id,
        label,
        icon,
        active,
        collapsed,
        shortcut,
        suffix,
    } = spec;
    let c = UiColors::of(cx);
    let palette = SidebarPalette::new(cx);
    let dark = cx.theme().mode.is_dark();
    let (fg, icon_color) = if active {
        (palette.selected_text, palette.selected_icon)
    } else {
        (palette.text, palette.icon)
    };
    let active_bg = c.primary.opacity(if dark { 0.15 } else { 0.13 });
    let active_border = c.primary.opacity(if dark { 0.42 } else { 0.36 });
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let hover_fg = palette.selected_text;
    let tooltip = label.clone();
    let selector = id.clone();
    let row = h_flex()
        .id(ElementId::Name(id.clone()))
        .debug_selector(move || selector.to_string())
        .keyboard_focusable(cx)
        .relative()
        .h(rems(if collapsed {
            COLLAPSED_ITEM_H_REM
        } else {
            EXPANDED_ITEM_H_REM
        }))
        .px_3()
        .gap_2p5()
        .rounded_full()
        .border_1()
        .text_color(fg)
        .when(collapsed, |d| d.justify_center().px_0())
        .when(active, |d| d.border_color(active_border).font_semibold())
        .when(!active, |d| {
            d.border_color(gpui_kit::transparent_black())
                .font_medium()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        })
        .cursor_pointer()
        .child(
            Icon::new(icon)
                .size(rems(if collapsed {
                    COLLAPSED_ICON_REM
                } else {
                    EXPANDED_ICON_REM
                }))
                .flex_shrink_0()
                .text_color(icon_color),
        )
        .when(!collapsed, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .child(label),
            )
            .children(suffix)
        })
        .when(collapsed, |d| {
            d.tooltip(move |window, cx| match shortcut {
                Some(kbd) => irori_ui::tooltip::with_kbd(tooltip.clone(), kbd, window, cx),
                None => irori_ui::tooltip::plain(tooltip.clone(), window, cx),
            })
        })
        .on_click(move |_, window, cx| on_click(window, cx));
    irori_ui::motion::selection_fill(id, row, active, active_bg)
}

/// A destination row. The active one carries a translucent capsule fill;
/// the others stay quiet until pointed at.
pub(crate) fn nav_item(item: NavItem, collapsed: bool, cx: &App) -> AnyElement {
    let shortcut = route_shortcut(&item.route);
    let route = item.route;
    nav_row(
        NavRowSpec {
            id: item.id.into(),
            label: item.label,
            icon: item.icon,
            active: item.active,
            collapsed,
            shortcut,
            suffix: item.suffix,
        },
        move |_, cx| {
            clear_active_addon_page(cx);
            nav::navigate(route.clone(), cx);
        },
        cx,
    )
}

/// Declarative extension `sidebar_page` row styled consistently with core nav
/// items and collapsing to an icon with tooltip below `NARROW_WINDOW_REM`.
pub(crate) fn addon_nav_item(
    entry: &irori_ui::hooks::AddonSidebarEntry,
    active: bool,
    collapsed: bool,
    cx: &App,
) -> AnyElement {
    let ext_id = entry.ext_id.clone();
    let selector: SharedString = format!("nav-addon-{}", entry.ext_id).into();
    nav_row(
        NavRowSpec {
            id: selector,
            label: entry.title.clone(),
            icon: IconName::Puzzle,
            active,
            collapsed,
            shortcut: None,
            suffix: None,
        },
        move |_, cx| set_active_addon_page(Some(ext_id.clone()), cx),
        cx,
    )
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
                .child(irori_ui_dialogs::tour::mark(
                    irori_ui_dialogs::tour::anchors::BIG_PICTURE,
                )),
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
        .h(rems(if collapsed {
            COLLAPSED_ITEM_H_REM
        } else {
            2.55
        }))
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
                .size(rems(if collapsed {
                    COLLAPSED_ICON_REM
                } else {
                    EXPANDED_ICON_REM
                }))
                .flex_shrink_0()
                .text_color(palette.selected_icon),
        )
        .when(!collapsed, |d| {
            d.child(
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .child(t("shell.nav.big_picture")),
            )
        })
        .when(collapsed, |d| {
            d.tooltip(move |window, cx| irori_ui::tooltip::plain(tooltip.clone(), window, cx))
        })
        .on_click(|_, _, cx| {
            clear_active_addon_page(cx);
            nav::navigate(Route::BigPicture, cx);
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
