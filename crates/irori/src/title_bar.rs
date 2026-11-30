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
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, TITLE_BAR_HEIGHT, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Render, RenderOnce, StatefulInteractiveElement as _, Styled as _,
    Window, WindowButton, WindowButtonLayout, WindowControlArea, WindowControls, div, px, relative,
    rems,
};
use irori_ui::components::{BrandMark, BrandWordmark};
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};
use irori_ui::style::{KeyboardFocusable as _, SidebarPalette};

use crate::sidebar;

/// Width reserved for macOS traffic lights by `gpui-kit::component::TitleBar`.
pub(crate) const MACOS_TRAFFIC_LIGHTS_PX: f32 = 80.;
/// Minimum expanded brand-rail width (in rem) when window buttons sit on the
/// left so the mark, wordmark and collapse button never clip at small zooms.
const MIN_EXPANDED_RAIL_REM: f32 = 7.25;
/// Compact brand-rail width (in rem) when the sidebar is collapsed and left
/// window controls already occupy the leading edge. At 16 px root size this is
/// 34 px (`TITLE_BAR_HEIGHT`), which aligns a single left window button
/// (`34 + 34 = 68 px`) directly with `sidebar::COLLAPSED_REM` (`4.25 rem`) and
/// gives macOS / 3-button GNOME a clean square slot around the `1.75 rem` mark.
const COMPACT_LEFT_RAIL_REM: f32 = 2.125;
/// Horizontal padding (in rem) on each side of the content-area title bar row.
pub(crate) const CONTENT_PADDING_REM: f32 = 0.75;
/// Title bar height in rem, giving the rounded search and downloads pills
/// clear vertical breathing room above the bottom divider across desktop zooms.
pub(crate) const BAR_HEIGHT_REM: f32 = 2.35;

/// Configuration for the brand rail aligned above the sidebar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RailConfig {
    /// Whether the current route shows the sidebar (and thus the brand rail).
    pub show: bool,
    /// Whether the sidebar is collapsed right now.
    pub collapsed: bool,
    /// Leading horizontal space (in px) already occupied by left window buttons
    /// or macOS traffic lights before our content starts.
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
pub(crate) fn brand_rail_width(collapsed: bool, left_inset_px: f32, rem_px: f32) -> Pixels {
    let target_px = if collapsed {
        sidebar::COLLAPSED_REM * rem_px
    } else {
        sidebar::WIDTH_REM * rem_px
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
        .h(rems(1.))
        .mx_1()
        .bg(cx.theme().border)
        .into_any_element()
}

/// Keeps left-button presses on an interactive title-bar control from bubbling
/// up to the title bar's drag/double-click handlers.
fn stop_drag(child: impl IntoElement) -> AnyElement {
    div()
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(child)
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
    let theme = cx.theme();
    let palette = SidebarPalette::new(cx);
    let hover_bg = palette.highlight;
    let fg = palette.selected_text;
    let toggle_tooltip = t("shell.nav.toggle_sidebar");

    let rail = h_flex()
        .id("title-bar-brand-rail")
        .debug_selector(|| "title-bar-brand-rail".into())
        .h_full()
        .w(width)
        .flex_shrink_0()
        .items_center()
        .border_r_1()
        .border_color(theme.sidebar_border);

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
                    .size(rems(1.75))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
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
                            .child(BrandMark::new(rems(1.46))),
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
                            .child(Icon::new(IconName::PanelLeftOpen).small()),
                    ),
            )
            .into_any_element()
    } else {
        rail.justify_between()
            .pl_2p5()
            .pr_2()
            .gap_1p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(BrandMark::new(rems(1.46)))
                    .child(BrandWordmark::new(rems(1.06), palette.text)),
            )
            .child(stop_drag(
                Button::new("toggle-sidebar")
                    .debug_selector(|| "toggle-sidebar".into())
                    .ghost()
                    .small()
                    .icon(IconName::PanelLeftClose)
                    .tooltip(toggle_tooltip)
                    .on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        on_toggle_sidebar(ev, window, cx);
                    }),
            ))
            .into_any_element()
    }
}

/// The command-palette trigger pill centred over the content area: left search
/// icon + short "Search" placeholder, right shortcut badge (`Ctrl K` / `⌘K`).
fn search_pill(
    open_palette: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let (pill_bg, pill_hover, kbd_bg) = if dark {
        (
            theme.secondary.opacity(0.72),
            theme.secondary,
            theme.background.opacity(0.75),
        )
    } else {
        (
            theme.background.opacity(0.78),
            theme.background,
            theme.muted.opacity(0.85),
        )
    };
    let pill_border = theme.border.opacity(0.45);
    let pill_hover_border = theme.border.opacity(0.85);
    let kbd_border = theme.border.opacity(0.35);
    let muted = theme.muted_foreground;
    let hover_fg = theme.foreground;
    let shortcut = if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl K"
    };

    h_flex()
        .id("open-palette")
        .debug_selector(|| "open-palette".into())
        .keyboard_focusable(cx)
        .relative()
        .w(rems(22.))
        .max_w_full()
        .min_w_0()
        .flex_shrink(1.)
        .h(rems(1.55))
        .pl_3()
        .pr_1()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_full()
        .bg(pill_bg)
        .border_1()
        .border_color(pill_border)
        .text_xs()
        .text_color(muted)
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
        .tooltip(|window, cx| Tooltip::new(t("shell.search.placeholder")).build(window, cx))
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Search).xsmall())
                .child(div().min_w_0().truncate().child(t("shell.search.short"))),
        )
        .child(
            div()
                .debug_selector(|| "open-palette-kbd".into())
                .flex_shrink_0()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(kbd_bg)
                .border_1()
                .border_color(kbd_border)
                .text_color(muted)
                .text_xs()
                .line_height(relative(1.))
                .child(shortcut),
        )
        .child(irori_ui::tour::mark(irori_ui::tour::anchors::PALETTE))
        .into_any_element()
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
    downloads: AnyElement,
) -> AnyElement {
    let nav = navigator(cx).read(cx);
    let onboarding = *nav.current() == Route::Onboarding;
    let (can_back, can_forward) = (nav.can_go_back(), nav.can_go_forward());
    let online = models(cx).accounts.read(cx).online;
    let working_offline = irori_ui::models::working_offline(cx);
    let playing = crate::playing::pill(cx);
    let rem_px = f32::from(window.rem_size());
    let rail_el = rail.show.then(|| {
        let width = brand_rail_width(rail.collapsed, rail.left_inset_px, rem_px);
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
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .when(!onboarding, |d| {
                            d.child(stop_drag(
                                Button::new("nav-back")
                                    .debug_selector(|| "nav-back".into())
                                    .ghost()
                                    .small()
                                    .icon(IconName::ChevronLeft)
                                    .tooltip(t("shell.nav.back"))
                                    .disabled(!can_back)
                                    .on_click(|_, _, cx| {
                                        cx.stop_propagation();
                                        nav::go_back(cx);
                                    }),
                            ))
                            .child(stop_drag(
                                Button::new("nav-forward")
                                    .debug_selector(|| "nav-forward".into())
                                    .ghost()
                                    .small()
                                    .icon(IconName::ChevronRight)
                                    .tooltip(t("shell.nav.forward"))
                                    .disabled(!can_forward)
                                    .on_click(|_, _, cx| {
                                        cx.stop_propagation();
                                        nav::go_forward(cx);
                                    }),
                            ))
                        }),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_center()
                        .when(!onboarding, |d| d.child(search_pill(open_palette, cx))),
                )
                .child(
                    h_flex()
                        .id("title-bar-status")
                        .debug_selector(|| "title-bar-status".into())
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .justify_end()
                        .children(playing)
                        .when(working_offline, |this| {
                            // The user's choice, so it is a button that undoes it.
                            this.child(
                                div()
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Button::new("working-offline")
                                            .debug_selector(|| "working-offline".into())
                                            .ghost()
                                            .small()
                                            .min_w_0()
                                            .icon(IconName::WifiOff)
                                            .label(t("shell.working_offline"))
                                            .tooltip(t("shell.working_offline.tooltip"))
                                            .on_click(|_, _, cx| {
                                                cx.stop_propagation();
                                                irori_ui::models::set_working_offline(false, cx);
                                            }),
                                    ),
                            )
                        })
                        .when(!online && !working_offline, |this| {
                            this.child(
                                h_flex()
                                    .id("offline")
                                    .min_w_0()
                                    .gap_1()
                                    .px_2()
                                    .text_xs()
                                    .text_color(cx.theme().warning)
                                    .child(Icon::new(IconName::WifiOff).xsmall())
                                    .child(div().min_w_0().truncate().child(t("shell.offline")))
                                    .tooltip(|window, cx| {
                                        Tooltip::new(t("shell.offline.tooltip")).build(window, cx)
                                    }),
                            )
                        })
                        .child(
                            div()
                                .debug_selector(|| "title-downloads".into())
                                .min_w_0()
                                .flex_shrink(1.)
                                .child(downloads),
                        ),
                ),
        )
        .into_any_element()
}

/// The buttons of one side to draw, in the layout's order: minimize and
/// maximize only where the window manager offers them, close always.
pub fn shown(side: &[Option<WindowButton>], controls: WindowControls) -> Vec<WindowButton> {
    side.iter()
        .flatten()
        .copied()
        .filter(|b| match b {
            WindowButton::Minimize => controls.minimize,
            WindowButton::Maximize => controls.maximize,
            WindowButton::Close => true,
        })
        .collect()
}

/// Whether gpui-kit's own bar already draws this layout.
pub fn is_kits_layout(layout: &WindowButtonLayout) -> bool {
    layout.left.iter().all(Option::is_none)
        && layout.right
            == [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ]
}

/// Whether a dragged title bar should move the window on the next move.
struct DragState {
    pressed: bool,
}

impl Render for DragState {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The title bar with the desktop's button layout around `content`.
#[derive(IntoElement)]
pub struct DesktopTitleBar {
    layout: WindowButtonLayout,
    content: AnyElement,
    background: Option<Hsla>,
}

impl DesktopTitleBar {
    pub fn new(layout: WindowButtonLayout, content: AnyElement) -> Self {
        Self {
            layout,
            content,
            background: None,
        }
    }

    /// Flat chrome background colour (opaque or translucent glass).
    pub fn flat(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }
}

fn button(kind: WindowButton, window: &Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let close = kind == WindowButton::Close;
    let (hover_bg, hover_fg, active_bg) = if close {
        (theme.danger, theme.danger_foreground, theme.danger_active)
    } else {
        (
            theme.secondary_hover,
            theme.secondary_foreground,
            theme.secondary_active,
        )
    };
    let icon = match kind {
        WindowButton::Minimize => IconName::WindowMinimize,
        WindowButton::Maximize if window.is_maximized() => IconName::WindowRestore,
        WindowButton::Maximize => IconName::WindowMaximize,
        WindowButton::Close => IconName::WindowClose,
    };
    div()
        .id(kind.id())
        .debug_selector(|| format!("window-button-{}", kind.id()))
        .flex()
        .w(TITLE_BAR_HEIGHT)
        .h_full()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .text_color(theme.foreground)
        .hover(|s| s.bg(hover_bg).text_color(hover_fg))
        .active(|s| s.bg(active_bg).text_color(hover_fg))
        // Not the start of a window drag.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            match kind {
                WindowButton::Minimize => window.minimize_window(),
                WindowButton::Maximize => window.zoom_window(),
                WindowButton::Close => window.remove_window(),
            }
        })
        .child(Icon::new(icon).small())
        .into_any_element()
}

impl RenderOnce for DesktopTitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let controls = window.window_controls();
        let left = shown(&self.layout.left, controls);
        let right = shown(&self.layout.right, controls);
        let state = window.use_state(cx, |_, _| DragState { pressed: false });
        let theme = cx.theme();
        let border = theme.title_bar_border;
        let background = self.background.unwrap_or(theme.title_bar);
        h_flex()
            .id("title-bar")
            .flex_shrink_0()
            .h(rems(BAR_HEIGHT_REM))
            .min_h(TITLE_BAR_HEIGHT)
            .border_b_1()
            .border_color(border)
            .bg(background)
            .window_control_area(WindowControlArea::Drag)
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    window.zoom_window();
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(&state, |s, _, _, _| s.pressed = true),
            )
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(&state, |s, _, _, _| s.pressed = false),
            )
            .on_mouse_down_out(window.listener_for(&state, |s, _, _, _| s.pressed = false))
            .on_mouse_move(window.listener_for(&state, |s, _, window, _| {
                if s.pressed {
                    s.pressed = false;
                    window.start_window_move();
                }
            }))
            .on_mouse_down(MouseButton::Right, |event, window, _| {
                window.show_window_menu(event.position)
            })
            .children(left.into_iter().map(|b| button(b, window, cx)))
            .child(h_flex().flex_1().min_w_0().h_full().child(self.content))
            .when(!right.is_empty(), |d| d.child(vertical_divider(cx)))
            .children(right.into_iter().map(|b| button(b, window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> WindowControls {
        WindowControls::default()
    }

    #[test]
    fn keeps_the_layouts_order_and_only_offered_buttons() {
        let side = [
            Some(WindowButton::Close),
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
        ];
        assert_eq!(
            shown(&side, all()),
            [
                WindowButton::Close,
                WindowButton::Minimize,
                WindowButton::Maximize
            ]
        );
        // A tiling compositor offers neither; close stays.
        let tiling = WindowControls {
            minimize: false,
            maximize: false,
            ..all()
        };
        assert_eq!(shown(&side, tiling), [WindowButton::Close]);
        assert!(shown(&[None, None, None], all()).is_empty());
    }

    #[test]
    fn knows_the_kits_own_arrangement() {
        let kit = WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        };
        assert!(is_kits_layout(&kit));
        let gnome = WindowButtonLayout {
            left: [None; 3],
            right: [Some(WindowButton::Close), None, None],
        };
        assert!(!is_kits_layout(&gnome));
        let left = WindowButtonLayout {
            left: [Some(WindowButton::Close), None, None],
            right: [None; 3],
        };
        assert!(!is_kits_layout(&left));
    }

    #[test]
    fn brand_rail_aligns_with_sidebar_across_window_button_layouts() {
        let rem = 18.;
        let expanded_sidebar = sidebar::WIDTH_REM * rem;
        let collapsed_sidebar = sidebar::COLLAPSED_REM * rem;

        // Right-side or server decorations (zero left inset): exact match.
        assert_eq!(brand_rail_width(false, 0., rem), px(expanded_sidebar));
        assert_eq!(brand_rail_width(true, 0., rem), px(collapsed_sidebar));

        // macOS traffic lights (80 px on left): expanded rail ends right on the
        // sidebar border; collapsed rail keeps a clean compact button slot.
        let mac_inset = title_bar_left_inset_px(true, false, true, 0, rem);
        assert_eq!(mac_inset, MACOS_TRAFFIC_LIGHTS_PX);
        assert_eq!(
            f32::from(brand_rail_width(false, mac_inset, rem)) + mac_inset,
            expanded_sidebar
        );
        assert_eq!(
            brand_rail_width(true, mac_inset, rem),
            px(COMPACT_LEFT_RAIL_REM * rem)
        );

        // GNOME with three left window buttons (3 * 34 = 102 px): expanded rail
        // still reaches the sidebar border; collapsed rail stays uncrushed.
        let gnome_left = title_bar_left_inset_px(false, false, false, 3, rem);
        assert_eq!(gnome_left, 3. * f32::from(TITLE_BAR_HEIGHT));
        assert_eq!(
            f32::from(brand_rail_width(false, gnome_left, rem)) + gnome_left,
            expanded_sidebar
        );
        assert_eq!(
            brand_rail_width(true, gnome_left, rem),
            px(COMPACT_LEFT_RAIL_REM * rem)
        );

        // GNOME with a single left button (e.g. close on left = 34 px): both
        // expanded and collapsed rails align directly with the sidebar border.
        let gnome_one_left = title_bar_left_inset_px(false, false, false, 1, rem);
        assert_eq!(gnome_one_left, f32::from(TITLE_BAR_HEIGHT));
        assert_eq!(
            f32::from(brand_rail_width(false, gnome_one_left, rem)) + gnome_one_left,
            expanded_sidebar
        );
        assert_eq!(
            f32::from(brand_rail_width(true, gnome_one_left, rem)) + gnome_one_left,
            collapsed_sidebar
        );

        // Fullscreen adds gpui-kit's `pl_3()` inset only when TitleBar is used,
        // never on DesktopTitleBar (e.g. GNOME right-only Close button).
        let kit_fs_inset = title_bar_left_inset_px(false, true, true, 0, rem);
        assert_eq!(kit_fs_inset, 0.75 * rem);
        assert_eq!(
            f32::from(brand_rail_width(false, kit_fs_inset, rem)) + kit_fs_inset,
            expanded_sidebar
        );
        let desktop_fs_inset = title_bar_left_inset_px(false, true, false, 0, rem);
        assert_eq!(desktop_fs_inset, 0.);
        assert_eq!(
            brand_rail_width(false, desktop_fs_inset, rem),
            px(expanded_sidebar)
        );

        // Small zoom (12 px rem) with three left buttons clamps to minimum so
        // the wordmark and collapse button never clip.
        let small_rem = 12.;
        assert_eq!(
            brand_rail_width(false, gnome_left, small_rem),
            px(MIN_EXPANDED_RAIL_REM * small_rem)
        );
    }

    #[test]
    fn right_controls_divider_only_shows_when_kit_draws_right_buttons() {
        assert!(!has_kit_right_controls(true, false, true));
        assert!(has_kit_right_controls(false, true, true));
        assert!(!has_kit_right_controls(false, true, false));
        assert!(has_kit_right_controls(false, false, false));
    }
}
