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
        .h(rems(1.2))
        .mx_1()
        .bg(irori_ui::surface::hairline_color(cx))
        .into_any_element()
}

/// Circular title-bar icon trigger sized to fill `BAR_HEIGHT_REM` comfortably
/// while blocking window drag/double-click handlers on mouse-down.
fn nav_icon_button(
    id: &'static str,
    icon: IconName,
    icon_rem: f32,
    tip: SharedString,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let fg = cx.theme().muted_foreground;
    let hover_fg = cx.theme().foreground;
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
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .when(enabled, |el| {
            el.keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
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
    let hover_bg = palette.highlight;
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
                SpringAnimation::new(sidebar::WIDTH_SPRING).to(target_w),
                |el, w| el.w(px(w)),
            )
            .into_any_element()
    } else {
        let brand_hover = irori_ui::surface::hover_wash(cx);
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
                    .hover(move |s| s.bg(brand_hover))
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
                1.15,
                toggle_tooltip,
                true,
                on_toggle_sidebar,
                cx,
            ))
            .with_spring(
                "brand-rail-width-spring",
                SpringAnimation::new(sidebar::WIDTH_SPRING).to(target_w),
                |el, w| el.w(px(w)),
            )
            .into_any_element()
    }
}

/// The command-palette trigger pill centred over the content area: left search
/// icon + short "Search" placeholder, right shortcut badge (`Ctrl K` / `⌘K`).
fn search_pill(
    compact: bool,
    open_palette: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let (pill_bg, pill_hover, kbd_bg) = if dark {
        (c.secondary.opacity(0.72), c.secondary, c.bg.opacity(0.75))
    } else {
        (c.bg.opacity(0.78), c.bg, c.muted_bg.opacity(0.85))
    };
    let pill_hover_border = c.border.opacity(0.85);
    let kbd_border = c.border.opacity(0.35);
    let (muted, hover_fg) = (c.muted, c.fg);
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
        .w(rems(24.))
        .max_w_full()
        .min_w_0()
        .flex_shrink(1.)
        .h(rems(2.0))
        .pl_3()
        .pr_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_full()
        .bg(pill_bg)
        .border_1()
        .border_color(irori_ui::surface::hairline_strong(cx))
        .text_sm()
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
        .tooltip(|window, cx| {
            irori_ui::tooltip::with_kbd(
                t("shell.search.placeholder"),
                if cfg!(target_os = "macos") {
                    "⌘K"
                } else {
                    "Ctrl+K"
                },
                window,
                cx,
            )
        })
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Search).size(rems(1.05)).flex_shrink_0())
                .child(div().min_w_0().truncate().child(t(if compact {
                    "ui.controller_hint.search"
                } else {
                    "shell.search.short"
                }))),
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
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(muted)
                .text_xs()
                .line_height(relative(1.))
                .child(shortcut),
        )
        .child(irori_ui::tour::mark(irori_ui::tour::anchors::PALETTE))
        .into_any_element()
}

fn viewer_mode_pill(compact: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let pill_bg = c.primary.opacity(if dark { 0.18 } else { 0.12 });
    let pill_hover = c.primary.opacity(if dark { 0.28 } else { 0.20 });
    let pill_border = c.primary.opacity(if dark { 0.42 } else { 0.34 });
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
        .bg(pill_bg)
        .border_1()
        .border_color(pill_border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(pill_hover))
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
    media: Option<AnyElement>,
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
                        .gap_0p5()
                        .when(!onboarding, |d| {
                            d.children(
                                [
                                    (
                                        "nav-back",
                                        IconName::ArrowLeft,
                                        "shell.nav.back",
                                        can_back,
                                        nav::go_back as fn(&mut App),
                                    ),
                                    (
                                        "nav-forward",
                                        IconName::ArrowRight,
                                        "shell.nav.forward",
                                        can_forward,
                                        nav::go_forward as fn(&mut App),
                                    ),
                                ]
                                .into_iter()
                                .map(
                                    |(id, icon, tip, enabled, cb)| {
                                        nav_icon_button(
                                            id,
                                            icon,
                                            1.2,
                                            t(tip),
                                            enabled,
                                            move |_, _, cx| cb(cx),
                                            cx,
                                        )
                                    },
                                ),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_center()
                        .when(!onboarding, |d| {
                            d.child(search_pill(compact, open_palette, cx))
                        }),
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
                        }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{WindowButton, WindowButtonLayout, WindowControls};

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

        // GNOME with a single left button (e.g. split close:minimize = 34 px):
        // expanded rail aligns directly with the sidebar border, collapsed rail
        // never shrinks below `COMPACT_LEFT_RAIL_REM` (keeping the 2.25 rem
        // toggle + focus ring unclipped at 16-18 px) and aligns with the
        // collapsed sidebar once the remaining width exceeds the floor (20+ px).
        let gnome_one_left = title_bar_left_inset_px(false, false, false, 1, rem);
        assert_eq!(gnome_one_left, f32::from(TITLE_BAR_HEIGHT));
        assert_eq!(
            f32::from(brand_rail_width(false, gnome_one_left, rem)) + gnome_one_left,
            expanded_sidebar
        );
        assert_eq!(
            brand_rail_width(true, gnome_one_left, rem),
            px(COMPACT_LEFT_RAIL_REM * rem)
        );
        let large_rem = 20.;
        assert_eq!(
            f32::from(brand_rail_width(true, gnome_one_left, large_rem)) + gnome_one_left,
            sidebar::COLLAPSED_REM * large_rem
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
