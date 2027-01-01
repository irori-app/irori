//! The integrated title bar: the brand rail aligned to the sidebar, back and
//! forward navigation, the centred command-palette pill, live status and
//! downloads controls, and desktop-specific window buttons.
//!
//! gpui-kit's `TitleBar` always ends with minimize, maximize and close. GNOME
//! and other desktops let the user move them (close on the left, only close,
//! a different order), and GPUI reads that choice (`App::button_layout`) and
//! signals its changes. With the default arrangement the shell keeps
//! gpui-kit's bar; otherwise it draws [`DesktopTitleBar`], which behaves the
//! same: dragging moves the window, a double click maximizes it, a right click
//! opens the window menu, and the buttons the window manager can't honour are
//! left out.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, TITLE_BAR_HEIGHT, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative, rems,
};
use irori_ui::components::{BrandMark, BrandWordmark};
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette, TEXT_CONTRAST, legible};

mod desktop;
pub(crate) use desktop::desktop_layout;
#[cfg(test)]
use desktop::is_kits_layout;
pub(crate) use desktop::{DesktopTitleBar, shown};

use crate::sidebar;
use irori_ui::theme::UiColors;

pub(crate) const MACOS_TRAFFIC_LIGHTS_PX: f32 = 80.;
const SEARCH_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "⌘K"
} else {
    "Ctrl+K"
};
const MIN_EXPANDED_RAIL_REM: f32 = 7.25;
/// Compact collapsed rail width when left controls occupy the leading edge.
/// Sized to clear the `2.25 rem` circular `collapsed-brand-toggle` plus its
/// `2 px` keyboard focus ring inside `.overflow_hidden()` at all desktop sizes.
const COMPACT_LEFT_RAIL_REM: f32 = 2.5;
pub(crate) const CONTENT_PADDING_REM: f32 = 0.75;
pub(crate) const BAR_HEIGHT_REM: f32 = 2.55;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RailConfig {
    pub show: bool,
    pub collapsed: bool,
    pub left_inset_px: f32,
}

/// Leading horizontal width (in px) reserved before the title bar's own content
/// by native/desktop window controls or fullscreen chrome padding.
pub(crate) fn title_bar_left_inset_px(
    is_macos: bool,
    is_fullscreen: bool,
    uses_kit_bar: bool,
    left_buttons: usize,
    rem_px: f32,
) -> f32 {
    if left_buttons > 0 {
        left_buttons as f32 * f32::from(TITLE_BAR_HEIGHT)
    } else if is_macos && !is_fullscreen {
        MACOS_TRAFFIC_LIGHTS_PX
    } else if is_fullscreen && uses_kit_bar {
        // gpui-kit's TitleBar adds `pl_3()` (0.75 rem) to `#bar` in fullscreen;
        // DesktopTitleBar does not.
        0.75 * rem_px
    } else {
        0.
    }
}

/// Width of the brand rail so its right border aligns with the sidebar border
/// wherever the leading window controls leave room, and stays usable when left
/// controls (macOS traffic lights or left-side GNOME buttons) take the corner.
#[cfg(test)]
pub(crate) fn brand_rail_width(collapsed: bool, left_inset_px: f32, rem_px: f32) -> Pixels {
    rail_width_for(collapsed, left_inset_px, rem_px, sidebar::WIDTH_REM)
}

fn rail_width_for(collapsed: bool, left_inset_px: f32, rem_px: f32, expanded_rem: f32) -> Pixels {
    let target_px = if collapsed {
        sidebar::COLLAPSED_REM * rem_px
    } else {
        expanded_rem * rem_px
    };
    if left_inset_px <= 0. {
        return px(target_px);
    }
    let min_px = if collapsed {
        COMPACT_LEFT_RAIL_REM * rem_px
    } else {
        MIN_EXPANDED_RAIL_REM * rem_px
    };
    px((target_px - left_inset_px).max(min_px))
}

/// Whether `gpui-kit`'s `TitleBar` renders window control buttons on the right
/// side of the bar (and thus warrants the 1 px vertical separator before them).
pub(crate) fn has_kit_right_controls(
    is_macos: bool,
    is_linux: bool,
    is_client_decorated: bool,
) -> bool {
    if is_macos {
        false
    } else if is_linux {
        is_client_decorated
    } else {
        true
    }
}

/// Subtle 1 px vertical divider separating app controls from window buttons.
pub(crate) fn vertical_divider(cx: &App) -> AnyElement {
    div()
        .debug_selector(|| "title-bar-controls-divider".into())
        .flex_shrink_0()
        .w(px(1.))
        .h(rems(1.2))
        .mx_1()
        .bg(irori_ui::surface::hairline_color(cx))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
enum NavState {
    Disabled,
    Normal,
    Selected,
}

/// Circular title-bar icon trigger sized to fill `BAR_HEIGHT_REM` comfortably
/// while blocking window drag/double-click handlers on mouse-down.
fn nav_icon_button(
    id: &'static str,
    icon: IconName,
    icon_rem: f32,
    tip: SharedString,
    state: NavState,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let enabled = state != NavState::Disabled;
    let selected = state == NavState::Selected;
    let (fill, hover, pressed) = sidebar::nav_fills(selected, cx);
    let theme = cx.theme();
    let fg = if selected {
        let surfaces =
            irori_ui::glass::chrome_surfaces(&[theme.title_bar], cx).map(|bg| bg.blend(pressed));
        legible(theme.primary, &surfaces, irori_ui::style::ICON_CONTRAST, cx)
    } else {
        sidebar::idle_icon(theme.muted_foreground, theme.foreground)
    };
    let hover_fg = if selected { fg } else { theme.foreground };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(rems(2.0))
        .rounded_full()
        .text_color(fg)
        .role(gpui_kit::Role::Button)
        .aria_label(tip.clone())
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .when(selected, |el| el.bg(fill))
        .when(enabled, |el| {
            el.keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(hover_fg))
                .active(move |s| s.bg(pressed))
                .on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    on_click(ev, window, cx);
                })
        })
        .when(!enabled, |el| el.opacity(0.38))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(icon).size(rems(icon_rem)))
        .into_any_element()
}

pub(crate) fn destination(item: sidebar::NavItem, cx: &App) -> AnyElement {
    let tip = match sidebar::route_shortcut(&item.route) {
        Some(key) => format!("{} ({key})", item.label).into(),
        None => item.label,
    };
    let warning = matches!(item.route, Route::Stores);
    let button = nav_icon_button(
        item.id,
        item.icon,
        sidebar::EXPANDED_ICON_REM,
        tip,
        if item.active {
            NavState::Selected
        } else {
            NavState::Normal
        },
        move |_, _, cx| {
            sidebar::clear_active_addon_page(cx);
            nav::navigate(item.route.clone(), cx);
        },
        cx,
    );
    div()
        .relative()
        .flex_shrink_0()
        .child(button)
        .when(item.suffix.is_some(), |d| {
            d.child(
                div()
                    .absolute()
                    .top_0p5()
                    .right_0p5()
                    .size_2()
                    .border_1()
                    .border_color(cx.theme().title_bar)
                    .rounded_full()
                    .bg(if warning {
                        cx.theme().warning
                    } else {
                        cx.theme().primary
                    }),
            )
        })
        .into_any_element()
}

/// The brand rail sitting above the sidebar: bonfire mark + wordmark + collapse
/// button when expanded, and the centred bonfire mark swapping to the expand
/// icon on hover (approved Option B) when collapsed.
fn brand_rail(
    collapsed: bool,
    width: Pixels,
    on_toggle_sidebar: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let palette = SidebarPalette::new(cx);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let pressed = irori_ui::surface::active_wash(cx);
    let fg = palette.selected_text;
    let toggle_tooltip = t("shell.nav.toggle_sidebar");
    let target_w = f32::from(width);

    let rail = h_flex()
        .id("title-bar-brand-rail")
        .debug_selector(|| "title-bar-brand-rail".into())
        .h_full()
        .overflow_hidden()
        .flex_shrink_0()
        .items_center();

    if collapsed {
        rail.justify_center()
            .child(
                div()
                    .id("toggle-sidebar")
                    .debug_selector(|| "toggle-sidebar".into())
                    .group("collapsed-brand-toggle")
                    .keyboard_focusable(cx)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(rems(2.25))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .active(move |s| s.bg(pressed))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        on_toggle_sidebar(ev, window, cx);
                    })
                    .tooltip(move |window, cx| {
                        Tooltip::new(toggle_tooltip.clone()).build(window, cx)
                    })
                    .child(
                        div()
                            .debug_selector(|| "collapsed-brand-mark".into())
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(1.)
                            .group_hover("collapsed-brand-toggle", |s| s.opacity(0.))
                            .child(BrandMark::new(rems(1.90))),
                    )
                    .child(
                        div()
                            .debug_selector(|| "collapsed-expand-icon".into())
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(fg)
                            .opacity(0.)
                            .group_hover("collapsed-brand-toggle", |s| s.opacity(1.))
                            .child(Icon::new(IconName::PanelLeftOpen).size(rems(1.25))),
                    ),
            )
            .with_spring(
                "brand-rail-width-spring",
                SpringAnimation::new(sidebar::WIDTH_SPRING)
                    .to(target_w)
                    .with_epsilon(0.25),
                |el, w| el.w(px(w)),
            )
            .into_any_element()
    } else {
        let library_tip = t("shell.nav.library");
        rail.justify_between()
            .pl_3()
            .pr_2()
            .gap_1p5()
            .child(
                h_flex()
                    .id("brand-home")
                    .debug_selector(|| "brand-home".into())
                    .keyboard_focusable(cx)
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .h(rems(2.1))
                    .pl_1()
                    .pr_2()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .active(move |s| s.bg(pressed))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                        nav::navigate(Route::Library, cx);
                    })
                    .tooltip(move |window, cx| Tooltip::new(library_tip.clone()).build(window, cx))
                    .child(BrandMark::new(rems(1.80)))
                    .child(BrandWordmark::new(rems(1.18), palette.text)),
            )
            .child(nav_icon_button(
                "toggle-sidebar",
                IconName::PanelLeftClose,
                sidebar::EXPANDED_ICON_REM,
                toggle_tooltip,
                NavState::Normal,
                on_toggle_sidebar,
                cx,
            ))
            .with_spring(
                "brand-rail-width-spring",
                SpringAnimation::new(sidebar::WIDTH_SPRING)
                    .to(target_w)
                    .with_epsilon(0.25),
                |el, w| el.w(px(w)),
            )
            .into_any_element()
    }
}

/// The command-palette trigger pill centred over the content area: left search
/// icon and right shortcut badge (`Ctrl+K` / `⌘K`) without placeholder text.
pub(crate) fn search_pill(
    open_palette: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let p = crate::palette::desktop::search(cx);
    use irori_settings_schema::settings::widgets::Look;
    let icon = p.look == Look::Icon;
    let width = match p.look {
        Look::Icon => 2.4,
        Look::Compact => f32::from(p.width.min(14)),
        _ => f32::from(p.width),
    };
    let (pill_bg, pill_hover, kbd_bg) = if dark {
        (c.secondary.opacity(0.72), c.secondary, c.bg.opacity(0.75))
    } else {
        (c.bg.opacity(0.78), c.bg, c.muted_bg.opacity(0.85))
    };
    let pressed = irori_ui::surface::active_wash(cx);
    let pill_hover_border = c.border.opacity(0.85);
    let kbd_border = c.border.opacity(0.35);
    let (muted, hover_fg) = (c.muted, c.fg);
    let shortcut = SEARCH_SHORTCUT;

    h_flex()
        .id("open-palette")
        .debug_selector(|| "open-palette".into())
        .keyboard_focusable(cx)
        .relative()
        .w(rems(width))
        .max_w_full()
        .min_w_0()
        .flex_shrink(1.)
        .h(rems(f32::from(p.height) / 10.))
        .pl_3()
        .pr_1p5()
        .gap_2()
        .items_center()
        .when_else(icon, |d| d.px_0().justify_center(), |d| d.justify_between())
        .rounded_full()
        .bg(pill_bg.opacity(if p.clear { 0. } else { 1. }))
        .border_1()
        .border_color(
            irori_ui::surface::hairline_strong(cx).opacity(if p.outline { 1. } else { 0. }),
        )
        .text_sm()
        .text_color(sidebar::idle_icon(muted, hover_fg))
        .active(move |s| s.bg(pill_hover.blend(pressed)))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(pill_hover)
                .border_color(pill_hover_border)
                .text_color(hover_fg)
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            open_palette(ev, window, cx);
        })
        .tooltip(move |window, cx| {
            irori_ui::tooltip::with_kbd(t("shell.search.placeholder"), shortcut, window, cx)
        })
        .child(
            Icon::new(IconName::Search)
                .size(rems(sidebar::EXPANDED_ICON_REM))
                .flex_shrink_0(),
        )
        .when(p.look == Look::Expanded, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(t("shell.search.placeholder")),
            )
        })
        .when(!icon, |d| {
            d.child(
                div()
                    .debug_selector(|| "open-palette-kbd".into())
                    .flex_shrink_0()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(kbd_bg)
                    .border_1()
                    .border_color(kbd_border)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(muted)
                    .text_xs()
                    .line_height(relative(1.))
                    .child(shortcut),
            )
        })
        .child(irori_ui_dialogs::tour::mark(
            irori_ui_dialogs::tour::anchors::PALETTE,
        ))
        .into_any_element()
}

fn viewer_mode_pill(compact: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let (fill, hover, pressed) = sidebar::nav_fills(true, cx);
    let pill_border = c.primary.opacity(if dark { 0.24 } else { 0.18 });
    let fg = legible(c.primary, &[cx.theme().title_bar], TEXT_CONTRAST, cx);
    h_flex()
        .id("viewer-mode-pill")
        .debug_selector(|| "viewer-mode-pill".into())
        .keyboard_focusable(cx)
        .when(compact, |el| el.size(rems(1.95)).justify_center())
        .when(!compact, |el| el.h(rems(1.95)).px_2p5().gap_1p5())
        .items_center()
        .flex_shrink_0()
        .rounded_full()
        .bg(fill)
        .border_1()
        .border_color(pill_border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .tooltip(|window, cx| Tooltip::new(t("shell.viewer_mode.tooltip")).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(|_, _, cx| {
            cx.stop_propagation();
            irori_ui::models::set_viewer_mode(false, cx);
        })
        .child(Icon::new(IconName::Eye).size(rems(1.0)))
        .when(!compact, |el| el.child(t("shell.viewer_mode")))
        .into_any_element()
}

#[derive(Default)]
pub(crate) struct Extras {
    pub media: Option<AnyElement>,
    pub left: Vec<AnyElement>,
    pub center: Vec<AnyElement>,
    pub right: Vec<AnyElement>,
    pub has_search: bool,
}

pub(crate) fn search_icon(
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let shortcut = SEARCH_SHORTCUT;
    nav_icon_button(
        "open-palette",
        IconName::Search,
        sidebar::EXPANDED_ICON_REM,
        format!("{} ({shortcut})", t("shell.search.placeholder")).into(),
        NavState::Normal,
        open,
        cx,
    )
}

fn history_buttons(back: bool, forward: bool, cx: &App) -> [AnyElement; 2] {
    [
        (
            "nav-back",
            IconName::ArrowLeft,
            "shell.nav.back",
            back,
            nav::go_back as fn(&mut App),
        ),
        (
            "nav-forward",
            IconName::ArrowRight,
            "shell.nav.forward",
            forward,
            nav::go_forward as fn(&mut App),
        ),
    ]
    .map(|(id, icon, tip, enabled, cb)| {
        nav_icon_button(
            id,
            icon,
            1.2,
            t(tip),
            if enabled {
                NavState::Normal
            } else {
                NavState::Disabled
            },
            move |_, _, cx| cb(cx),
            cx,
        )
    })
}

/// The title bar's interior: optional sidebar-aligned brand rail followed by
/// the three-track content-area row (navigation arrows, centred search pill,
/// and live status + downloads group).
///
/// The three content tracks grow equally from nothing, so the search pill stays
/// centred over the content area regardless of how wide the playing pill or
/// downloads pill becomes. In narrow windows the tracks share the bar and the
/// search pill shortens instead of overlapping the status group.
pub(crate) fn content(
    window: &Window,
    cx: &mut App,
    rail: RailConfig,
    on_toggle_sidebar: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    open_palette: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    extras: Extras,
    downloads: AnyElement,
) -> AnyElement {
    let nav = navigator(cx).read(cx);
    let onboarding = *nav.current() == Route::Onboarding;
    let (can_back, can_forward) = (nav.can_go_back(), nav.can_go_forward());
    let online = models(cx).accounts.read(cx).online;
    let working_offline = irori_ui::models::working_offline(cx);
    let viewer_mode = irori_ui::models::viewer_mode(cx);
    let playing = crate::playing::pill(cx);
    let rem_px = f32::from(window.rem_size());
    let compact = f32::from(irori_ui::style::visible_size(window).width) < 75. * rem_px;
    use irori_settings_schema::settings::widgets::Trigger;
    let prefs = crate::palette::desktop::search(cx);
    let Extras {
        media,
        left,
        center,
        right,
        has_search,
    } = extras;
    let trigger = if has_search {
        Trigger::Center
    } else {
        prefs.trigger
    };
    let show = !has_search
        && prefs.trigger != Trigger::Bottom
        && (prefs.trigger != Trigger::Sidebar || !rail.show || rail.collapsed);
    let rail_el = rail.show.then(|| {
        let width = rail_width_for(
            rail.collapsed,
            rail.left_inset_px,
            rem_px,
            sidebar::expanded_width(window, cx),
        );
        brand_rail(rail.collapsed, width, on_toggle_sidebar, cx)
    });

    h_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .children(rail_el)
        .child(
            h_flex()
                .debug_selector(|| "title-bar-content".into())
                .flex_1()
                .min_w_0()
                .h_full()
                .px(rems(CONTENT_PADDING_REM))
                .gap_2()
                .items_center()
                .child(
                    h_flex()
                        .debug_selector(|| "title-bar-nav".into())
                        .when(trigger != Trigger::Left, |d| d.flex_1())
                        .min_w_0()
                        .items_center()
                        .gap_0p5()
                        .when(!left.is_empty(), |el| {
                            el.min_w(rems(4.5 + 2.25 * left.len() as f32))
                        })
                        .when(!onboarding, |d| {
                            d.children(history_buttons(can_back, can_forward, cx))
                                .children(left)
                        }),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .when(!center.is_empty(), |el| {
                            el.min_w(rems(2.25 * center.len() as f32))
                        })
                        .when(trigger == Trigger::Left, |d| d.justify_start())
                        .when(trigger == Trigger::Right, |d| d.justify_end())
                        .when(!onboarding && show, |d| {
                            d.child(search_pill(open_palette, cx))
                        })
                        .children(center),
                )
                .child(
                    h_flex()
                        .id("title-bar-status")
                        .debug_selector(|| "title-bar-status".into())
                        .when(trigger != Trigger::Right, |d| d.flex_1())
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .when(!right.is_empty(), |el| {
                            el.min_w(rems(2.4 * right.len() as f32 + 2.5))
                        })
                        .justify_end()
                        .when(!onboarding, |status| {
                            status
                                .children(playing)
                                .when(viewer_mode, |this| {
                                    this.child(viewer_mode_pill(compact, cx))
                                })
                                .when(working_offline, |this| {
                                    // The user's choice, so it is a button that undoes it.
                                    this.child(
                                        div()
                                            .flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                                window.prevent_default();
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Button::new("working-offline")
                                                    .debug_selector(|| "working-offline".into())
                                                    .ghost()
                                                    .rounded_full()
                                                    .h(rems(1.95))
                                                    .min_w_0()
                                                    .icon(
                                                        Icon::new(IconName::WifiOff)
                                                            .size(rems(1.0)),
                                                    )
                                                    .accessibility_label(t("shell.working_offline"))
                                                    .when(!compact, |b| {
                                                        b.label(t("shell.working_offline"))
                                                    })
                                                    .tooltip(t("shell.working_offline.tooltip"))
                                                    .on_click(|_, _, cx| {
                                                        cx.stop_propagation();
                                                        irori_ui::models::set_working_offline(
                                                            false, cx,
                                                        );
                                                    }),
                                            ),
                                    )
                                })
                                .when(!online && !working_offline, |this| {
                                    this.child(
                                        h_flex()
                                            .id("offline")
                                            .flex_shrink_0()
                                            .when(compact, |el| {
                                                el.size(rems(1.95)).justify_center()
                                            })
                                            .when(!compact, |el| el.h(rems(1.95)).px_2().gap_1p5())
                                            .items_center()
                                            .text_xs()
                                            .text_color(cx.theme().warning)
                                            .child(Icon::new(IconName::WifiOff).size(rems(1.0)))
                                            .when(!compact, |el| {
                                                el.child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(t("shell.offline")),
                                                )
                                            })
                                            .tooltip(|window, cx| {
                                                Tooltip::new(t("shell.offline.tooltip"))
                                                    .build(window, cx)
                                            }),
                                    )
                                })
                                .when_some(media, |this, pill| this.child(pill))
                                .child(
                                    div()
                                        .debug_selector(|| "title-downloads".into())
                                        .min_w_0()
                                        .flex_shrink(1.)
                                        .child(downloads),
                                )
                                .children(right)
                        }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "title_bar_tests.rs"]
mod tests;
