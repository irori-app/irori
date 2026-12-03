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
    let (icon, tip_key, area) = match kind {
        WindowButton::Minimize => (
            IconName::WindowMinimize,
            "shell.window.minimize",
            WindowControlArea::Min,
        ),
        WindowButton::Maximize if window.is_maximized() => (
            IconName::WindowRestore,
            "shell.window.restore",
            WindowControlArea::Max,
        ),
        WindowButton::Maximize => (
            IconName::WindowMaximize,
            "shell.window.maximize",
            WindowControlArea::Max,
        ),
        WindowButton::Close => (
            IconName::WindowClose,
            "shell.window.close",
            WindowControlArea::Close,
        ),
    };
    div()
        .flex()
        .w(TITLE_BAR_HEIGHT)
        .h_full()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .child(
            div()
                .id(kind.id())
                .debug_selector(|| format!("window-button-{}", kind.id()))
                .flex()
                .size(rems(1.75))
                .rounded(rems(0.55))
                .flex_shrink_0()
                .justify_center()
                .items_center()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .active(move |s| s.bg(active_bg).text_color(hover_fg))
                .tooltip(move |window, cx| Tooltip::new(t(tip_key)).build(window, cx))
                .when(cfg!(target_os = "windows"), |el| {
                    el.window_control_area(area)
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
                .child(Icon::new(icon).small()),
        )
        .into_any_element()
}

impl RenderOnce for DesktopTitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let controls = window.window_controls();
        let left = shown(&self.layout.left, controls);
        let right = shown(&self.layout.right, controls);
        let state = window.use_state(cx, |_, _| DragState { pressed: false });
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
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
            .when(!left.is_empty(), |d| {
                d.child(
                    h_flex()
                        .h_full()
                        .items_center()
                        .children(left.into_iter().map(|b| button(b, window, cx))),
                )
            })
            .child(h_flex().flex_1().min_w_0().h_full().child(self.content))
            .when(!right.is_empty(), |d| {
                d.child(super::vertical_divider(cx)).child(
                    h_flex()
                        .h_full()
                        .items_center()
                        .pr_0p5()
                        .children(right.into_iter().map(|b| button(b, window, cx))),
                )
            })
    }
}
