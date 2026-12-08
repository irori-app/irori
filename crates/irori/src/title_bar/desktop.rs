//! Custom client-side desktop title bar with floating rounded squircle window
//! controls for Linux CSD and Windows (preserving Windows Snap Layouts via
//! `WindowControlArea` while macOS keeps its native traffic lights).

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TITLE_BAR_HEIGHT, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Render, RenderOnce, StatefulInteractiveElement as _, Styled as _, Window, WindowButton,
    WindowButtonLayout, WindowControlArea, WindowControls, div, rems,
};
use irori_ui::i18n::t;

use super::BAR_HEIGHT_REM;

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

/// Button layout for [`DesktopTitleBar`]: active on Windows and Linux CSD so
/// window controls render as floating rounded squircles while macOS keeps its
/// native traffic lights.
pub(crate) fn desktop_layout(cx: &App, is_client_decorated: bool) -> Option<WindowButtonLayout> {
    if cfg!(target_os = "macos") {
        return None;
    }
    if cfg!(target_os = "windows") || is_client_decorated {
        return Some(cx.button_layout().unwrap_or(WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        }));
    }
    None
}

/// Whether gpui-kit's own bar already draws this layout.
#[allow(dead_code)] // Retained for layout unit tests.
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
    show_divider: bool,
}

impl DesktopTitleBar {
    pub fn new(layout: WindowButtonLayout, content: AnyElement) -> Self {
        Self {
            layout,
            content,
            background: None,
            show_divider: true,
        }
    }

    /// Flat chrome background colour (opaque or translucent glass).
    pub fn flat(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }

    /// Whether to draw the 1 px vertical separator before right-side window
    /// buttons (omitted when the bar has no app controls, e.g. onboarding).
    pub fn divider(mut self, show: bool) -> Self {
        self.show_divider = show;
        self
    }
}

fn button(kind: WindowButton, trailing_edge: bool, window: &Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let close = kind == WindowButton::Close;
    let (hover_bg, hover_fg, active_bg) = if close {
        let h = theme.danger.opacity(if dark { 0.24 } else { 0.16 });
        let a = theme.danger.opacity(if dark { 0.36 } else { 0.26 });
        (h, theme.danger, a)
    } else {
        (
            irori_ui::surface::hover_wash(cx),
            theme.foreground,
            irori_ui::surface::active_wash(cx),
        )
    };
    let (icon, tip_key, area, group_name, face_id) = match kind {
        WindowButton::Minimize => (
            IconName::WindowMinimize,
            "shell.window.minimize",
            WindowControlArea::Min,
            "window-button-minimize",
            "minimize-face",
        ),
        WindowButton::Maximize if window.is_maximized() => (
            IconName::WindowRestore,
            "shell.window.restore",
            WindowControlArea::Max,
            "window-button-maximize",
            "maximize-face",
        ),
        WindowButton::Maximize => (
            IconName::WindowMaximize,
            "shell.window.maximize",
            WindowControlArea::Max,
            "window-button-maximize",
            "maximize-face",
        ),
        WindowButton::Close => (
            IconName::WindowClose,
            "shell.window.close",
            WindowControlArea::Close,
            "window-button-close",
            "close-face",
        ),
    };
    div()
        .id(kind.id())
        .debug_selector(|| group_name.into())
        .group(group_name)
        .flex()
        .w(TITLE_BAR_HEIGHT)
        .h_full()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .cursor_pointer()
        .when(trailing_edge, |el| el.pr_0p5())
        .tooltip(move |window, cx| Tooltip::new(t(tip_key)).build(window, cx))
        .when(cfg!(target_os = "windows"), |el| {
            // Claim the full slot for WM_NCHITTEST (including the top-right corner
            // when maximized) and occlude any underlying hitboxes.
            el.occlude().window_control_area(area)
        })
        .when(!cfg!(target_os = "windows"), |el| {
            el.on_mouse_down(MouseButton::Left, |_, window, cx| {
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
        })
        .child(
            div()
                .id(face_id)
                .flex()
                .size(rems(1.75))
                .rounded(rems(0.55))
                .flex_shrink_0()
                .justify_center()
                .items_center()
                .text_color(theme.muted_foreground)
                .group_hover(group_name, move |s| s.bg(hover_bg).text_color(hover_fg))
                .group_active(group_name, move |s| s.bg(active_bg).text_color(hover_fg))
                .child(Icon::new(icon).small()),
        )
        .into_any_element()
}

impl RenderOnce for DesktopTitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let controls = window.window_controls();
        let left = shown(&self.layout.left, controls);
        let right = shown(&self.layout.right, controls);
        let right_len = right.len();
        let state = window.use_state(cx, |_, _| DragState { pressed: false });
        let theme = cx.theme();
        let background = self.background.unwrap_or(theme.title_bar);
        h_flex()
            .id("title-bar")
            .debug_selector(|| "desktop-title-bar".into())
            .flex_shrink_0()
            .h(rems(BAR_HEIGHT_REM))
            .min_h(TITLE_BAR_HEIGHT)
            .bg(background)
            // On Windows, `WM_NCHITTEST` (`HTCAPTION`) handles drag, double-click
            // maximize/restore, and the right-click system menu natively. Keep the
            // manual CSD listeners Linux-only so they never double-toggle zoom or
            // interfere with non-client button clicks on Windows.
            .when(!cfg!(target_os = "windows"), |bar| {
                bar.on_click(|event, window, _| {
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
            })
            .when(!left.is_empty(), |d| {
                d.child(
                    h_flex()
                        .h_full()
                        .items_center()
                        .children(left.into_iter().map(|b| button(b, false, window, cx))),
                )
            })
            .child(
                // Keep `WindowControlArea::Drag` strictly on the middle sibling, never
                // on the parent `#title-bar`: GPUI iterates `window_control_hitboxes` in
                // paint order, so a parent `Drag` area shadows child `Min`/`Max`/`Close`
                // areas during `WM_NCHITTEST` on Windows.
                h_flex()
                    .debug_selector(|| "title-bar-drag-area".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .child(self.content)
                    .when(right_len > 0 && self.show_divider, |d| {
                        d.child(super::vertical_divider(cx))
                    }),
            )
            .when(right_len > 0, |d| {
                d.child(
                    h_flex().h_full().items_center().children(
                        right
                            .into_iter()
                            .enumerate()
                            .map(|(i, b)| button(b, i + 1 == right_len, window, cx)),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Context, TestAppContext, VisualTestContext, px, size};

    struct BarHarness {
        layout: WindowButtonLayout,
        show_divider: bool,
    }

    impl Render for BarHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                DesktopTitleBar::new(self.layout, div().size_full().into_any_element())
                    .divider(self.show_divider),
            )
        }
    }

    #[gpui_kit::test]
    fn drag_area_never_overlaps_window_buttons_and_buttons_fill_bar_height(
        cx: &mut TestAppContext,
    ) {
        let _ = crate::shell::title_bar_tests::start(cx);

        let right_layout = WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        };
        let left_layout = WindowButtonLayout {
            left: [
                Some(WindowButton::Close),
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
            ],
            right: [None; 3],
        };

        for (label, layout, check_right_edge) in [
            ("right-controls", right_layout, true),
            ("left-controls", left_layout, false),
        ] {
            let window = cx.open_window(size(px(900.), px(64.)), |_, _| BarHarness {
                layout,
                show_divider: true,
            });
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            vcx.update(|window, cx| {
                window.set_rem_size(px(18.));
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();

            let bar = vcx
                .debug_bounds("desktop-title-bar")
                .expect("desktop-title-bar rendered");
            let drag = vcx
                .debug_bounds("title-bar-drag-area")
                .expect("title-bar-drag-area rendered");
            let min = vcx
                .debug_bounds("window-button-minimize")
                .expect("minimize rendered");
            let max = vcx
                .debug_bounds("window-button-maximize")
                .expect("maximize rendered");
            let close = vcx
                .debug_bounds("window-button-close")
                .expect("close rendered");

            for (name, bounds) in [("minimize", min), ("maximize", max), ("close", close)] {
                let horiz_overlap = bounds.left() < drag.right() && bounds.right() > drag.left();
                let vert_overlap = bounds.top() < drag.bottom() && bounds.bottom() > drag.top();
                assert!(
                    !(horiz_overlap && vert_overlap),
                    "{label}: drag area {drag:?} must not overlap {name} button {bounds:?}"
                );
                assert!(
                    (f32::from(bounds.top()) - f32::from(bar.top())).abs() < 0.5
                        && (f32::from(bounds.bottom()) - f32::from(bar.bottom())).abs() < 0.5,
                    "{label}: {name} button {bounds:?} must span full title bar height {bar:?}"
                );
            }

            if check_right_edge {
                assert!(
                    (f32::from(close.right()) - f32::from(bar.right())).abs() < 0.5,
                    "{label}: close button {close:?} must reach the right edge of {bar:?} (Fitts's law)"
                );
                assert!(
                    vcx.debug_bounds("title-bar-controls-divider").is_some(),
                    "{label}: divider renders before right-side window buttons by default"
                );
            }
        }

        // Onboarding suppresses the divider so no orphan line sits next to window buttons.
        let hidden_div_win = cx.open_window(size(px(900.), px(64.)), |_, _| BarHarness {
            layout: right_layout,
            show_divider: false,
        });
        let mut hidden_vcx = VisualTestContext::from_window(hidden_div_win.into(), cx);
        hidden_vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        hidden_vcx.run_until_parked();
        assert!(
            hidden_vcx
                .debug_bounds("title-bar-controls-divider")
                .is_none(),
            "divider must be omitted when .divider(false) is set"
        );
    }
}
