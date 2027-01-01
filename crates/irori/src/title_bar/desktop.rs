//! Custom client-side desktop title bar with floating circular window
//! controls for Linux CSD and Windows (preserving Windows Snap Layouts via
//! `WindowControlArea` while macOS keeps its native traffic lights).

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, TITLE_BAR_HEIGHT, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Render, RenderOnce, StatefulInteractiveElement as _, Styled as _, Window, WindowButton,
    WindowButtonLayout, WindowControlArea, WindowControls, div, rems,
};
use irori_ui::i18n::t;

use super::BAR_HEIGHT_REM;

const DEFAULT_RIGHT_ORDER: [WindowButton; 3] = [
    WindowButton::Minimize,
    WindowButton::Maximize,
    WindowButton::Close,
];

const DEFAULT_LEFT_ORDER: [WindowButton; 3] = [
    WindowButton::Close,
    WindowButton::Minimize,
    WindowButton::Maximize,
];

fn default_layout() -> WindowButtonLayout {
    WindowButtonLayout {
        left: [None; 3],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    }
}

fn button_rank(button: WindowButton, order: [WindowButton; 3]) -> usize {
    order
        .iter()
        .position(|candidate| *candidate == button)
        .unwrap_or(order.len())
}

fn collect_unique(
    side: &[Option<WindowButton>; 3],
    seen: &mut Vec<WindowButton>,
) -> Vec<WindowButton> {
    let mut out = Vec::with_capacity(3);
    for button in side.iter().flatten().copied() {
        if !seen.contains(&button) {
            seen.push(button);
            out.push(button);
        }
    }
    out
}

fn insert_missing(side: &mut Vec<WindowButton>, seen: &[WindowButton], order: [WindowButton; 3]) {
    for button in order {
        if seen.contains(&button) || side.contains(&button) {
            continue;
        }
        let rank = button_rank(button, order);
        let insert_at = side
            .iter()
            .rposition(|existing| button_rank(*existing, order) < rank)
            .map_or(0, |idx| idx + 1);
        side.insert(insert_at, button);
    }
}

fn to_side_array(buttons: &[WindowButton]) -> [Option<WindowButton>; 3] {
    [
        buttons.first().copied(),
        buttons.get(1).copied(),
        buttons.get(2).copied(),
    ]
}

/// Normalize a desktop's preferred window button layout so Minimize, Maximize,
/// and Close are always present exactly once while preserving the desktop's
/// side placement and relative button order.
///
/// Desktop preferences like GNOME's default `appmenu:close` omit Minimize and
/// Maximize visually even though the window manager supports both. Completing
/// the layout here lets [`shown`] remain the single filter for compositors that
/// genuinely report `minimize = false` or `maximize = false` (e.g. tiling WMs).
pub(crate) fn normalize_layout(layout: Option<WindowButtonLayout>) -> WindowButtonLayout {
    let Some(raw) = layout else {
        return default_layout();
    };

    let mut seen = Vec::with_capacity(3);
    let mut left = collect_unique(&raw.left, &mut seen);
    let mut right = collect_unique(&raw.right, &mut seen);

    if left.is_empty() && right.is_empty() {
        return default_layout();
    }

    if seen.len() < 3 {
        if right.is_empty() {
            insert_missing(&mut left, &seen, DEFAULT_LEFT_ORDER);
        } else {
            insert_missing(&mut right, &seen, DEFAULT_RIGHT_ORDER);
        }
    }

    WindowButtonLayout {
        left: to_side_array(&left),
        right: to_side_array(&right),
    }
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

/// Button layout for [`DesktopTitleBar`]: active on Windows and Linux CSD so
/// window controls render as floating circles while macOS keeps its
/// native traffic lights.
pub(crate) fn desktop_layout(cx: &App, is_client_decorated: bool) -> Option<WindowButtonLayout> {
    if cfg!(target_os = "macos") {
        return None;
    }
    if cfg!(target_os = "windows") || is_client_decorated {
        return Some(normalize_layout(cx.button_layout()));
    }
    None
}

/// Whether gpui-kit's own bar already draws this layout.
#[cfg(test)]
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
            layout: normalize_layout(Some(layout)),
            content,
            background: None,
            show_divider: true,
        }
    }

    /// Normalize a desktop button layout with the same rules used by
    /// [`desktop_layout`] and [`DesktopTitleBar::new`].
    #[cfg(test)]
    pub fn normalized_layout(layout: Option<WindowButtonLayout>) -> WindowButtonLayout {
        normalize_layout(layout)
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

struct ButtonSpec {
    icon: IconName,
    tip_key: &'static str,
    area: WindowControlArea,
    group_name: &'static str,
    face_id: &'static str,
}

fn button_spec(kind: WindowButton, maximized: bool) -> ButtonSpec {
    match kind {
        WindowButton::Minimize => ButtonSpec {
            icon: IconName::WindowMinimize,
            tip_key: "shell.window.minimize",
            area: WindowControlArea::Min,
            group_name: "window-button-minimize",
            face_id: "minimize-face",
        },
        WindowButton::Maximize if maximized => ButtonSpec {
            icon: IconName::WindowRestore,
            tip_key: "shell.window.restore",
            area: WindowControlArea::Max,
            group_name: "window-button-maximize",
            face_id: "maximize-face",
        },
        WindowButton::Maximize => ButtonSpec {
            icon: IconName::WindowMaximize,
            tip_key: "shell.window.maximize",
            area: WindowControlArea::Max,
            group_name: "window-button-maximize",
            face_id: "maximize-face",
        },
        WindowButton::Close => ButtonSpec {
            icon: IconName::WindowClose,
            tip_key: "shell.window.close",
            area: WindowControlArea::Close,
            group_name: "window-button-close",
            face_id: "close-face",
        },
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
    let spec = button_spec(kind, window.is_maximized());
    // Keep the floating circular face inside the fixed `TITLE_BAR_HEIGHT` (34 px)
    // slot at enlarged root font sizes (20-22 px rem) so adjacent faces never
    // overlap and the trailing close face never clips past the title bar edge.
    let rem_px = f32::from(window.rem_size()).max(1.0);
    let max_face_rem = (f32::from(TITLE_BAR_HEIGHT) - 4.0) / rem_px;
    let face_rem = 1.80_f32.min(max_face_rem);
    let face_scale = face_rem / 1.80;
    let icon_rem = 1.05 * face_scale;
    let group_name = spec.group_name;
    let face_id = spec.face_id;
    let tip_key = spec.tip_key;
    div()
        .id(kind.id())
        .debug_selector(move || group_name.into())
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
            el.occlude().window_control_area(spec.area)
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
                .debug_selector(move || face_id.into())
                .flex()
                .size(rems(face_rem))
                .rounded_full()
                .flex_shrink_0()
                .justify_center()
                .items_center()
                .text_color(crate::sidebar::idle_icon(
                    theme.muted_foreground,
                    theme.foreground,
                ))
                .group_hover(group_name, move |s| s.bg(hover_bg).text_color(hover_fg))
                .group_active(group_name, move |s| s.bg(active_bg).text_color(hover_fg))
                .child(Icon::new(spec.icon).size(rems(icon_rem))),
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
#[path = "desktop_tests.rs"]
mod tests;
