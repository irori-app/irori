//! Logical display coordinates. A docked list and its conversation avoid
//! the bubble and the desktop panel, including monitors left of the origin.
use gpui_kit::{
    App, Bounds, Pixels, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind,
    WindowOptions, point, px, size,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dock {
    pub display: Bounds<Pixels>,
    pub left: bool,
    pub y: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Surface {
    List,
    Free,
    Chat,
}

impl Dock {
    pub fn bubble(self) -> Bounds<Pixels> {
        let d = self.display;
        let side = px(64.) * self.scale;
        let gap = px(14.);
        let x = if self.left {
            gap
        } else {
            d.size.width - side - gap
        };
        let travel = (d.size.height - side - gap * 2.).max(px(0.));
        Bounds::new(
            d.origin + point(x, gap + travel * self.y.clamp(0., 1.)),
            size(side, side),
        )
    }

    pub fn dropped(self, center: gpui_kit::Point<Pixels>) -> (bool, f32) {
        let local = center - self.display.origin;
        let edge = self.bubble().size.height * 0.5 + px(14.);
        let range = (self.display.size.height - edge * 2.).max(px(1.));
        (
            local.x < self.display.size.width * 0.5,
            ((local.y - edge) / range).clamp(0., 1.),
        )
    }

    pub fn panel(self, which: Surface, parent: Option<Bounds<Pixels>>) -> Bounds<Pixels> {
        let screen = self.display;
        let b = self.bubble();
        let gap = px(10.);
        let low = screen.origin + point(gap, gap);
        let high = screen.origin + point(screen.size.width - gap, screen.size.height - gap);
        let width = (px(352.) * self.scale).min(high.x - low.x);
        let height = (px(596.) * self.scale).min(high.y - low.y);
        let right = high.x - width;
        let bottom = high.y - height;
        let x = if self.left { low.x } else { right };
        let mut origin = point(x, b.origin.y - height - gap);
        if origin.y < low.y {
            if b.bottom() + gap + height <= high.y {
                origin.y = b.bottom() + gap;
            } else {
                origin.y = (b.center().y - height * 0.5).clamp(low.y, bottom);
                origin.x = if self.left {
                    (b.right() + gap).min(right)
                } else {
                    (b.left() - width - gap).max(low.x)
                };
            }
        }
        if which == Surface::Free {
            origin = point((low.x + right) * 0.5, (low.y + bottom) * 0.5);
        } else if which == Surface::Chat {
            let anchor = parent.unwrap_or(Bounds::new(origin, size(width, height)));
            let left = anchor.left() - width - gap;
            let other = anchor.right() + gap;
            origin.x = if left >= low.x {
                left
            } else if other <= right {
                other
            } else if self.left {
                right
            } else {
                low.x
            };
            origin.y = anchor.top().clamp(low.y, bottom);
        }
        Bounds::new(origin, size(width, height))
    }
}

pub(super) fn options(kind: WindowKind, bounds: Bounds<Pixels>, bubble: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: !bubble,
        show: true,
        kind,
        is_movable: !bubble,
        is_resizable: !bubble,
        is_minimizable: !bubble,
        window_min_size: (!bubble).then_some(size(px(300.), px(360.))),
        app_id: Some("app.irori.Irori".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        ..WindowOptions::default()
    }
}

pub(super) fn bubble_kind(dock: Dock, cx: &App) -> WindowKind {
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let side = if dock.left {
            Anchor::LEFT
        } else {
            Anchor::RIGHT
        };
        let gap = px(14.);
        let y = dock.bubble().origin.y - dock.display.origin.y;
        return WindowKind::LayerShell(LayerShellOptions {
            namespace: "irori-friends".into(),
            layer: Layer::Top,
            anchor: Anchor::TOP | side,
            margin: Some((y, gap, px(0.), gap)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _platform = (dock, cx);
    // An independent, non-activating window. A transient would minimize
    // together with the launcher on X11.
    WindowKind::PopUp
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn friends_bubble_snaps_and_keeps_windows_on_the_display() {
        for (w, h) in [(960., 600.), (1280., 800.), (1440., 900.), (3440., 1440.)] {
            let screen = Bounds::new(point(px(-w), px(36.)), size(px(w), px(h)));
            for left in [true, false] {
                for y in [0., 0.33, 0.64, 1.] {
                    let d = Dock {
                        display: screen,
                        left,
                        y,
                        scale: 1.,
                    };
                    let b = d.bubble();
                    let (l, ratio) = d.dropped(b.center());
                    assert_eq!(l, left);
                    assert!((ratio - y).abs() < 0.001);
                    let list = d.panel(Surface::List, None);
                    let chat = d.panel(Surface::Chat, Some(list));
                    assert!(!b.intersects(&list));
                    assert!(!chat.intersects(&list));
                    for r in [b, list, chat, d.panel(Surface::Free, None)] {
                        assert!(r.left() >= screen.left() && r.right() <= screen.right());
                        assert!(r.top() >= screen.top() && r.bottom() <= screen.bottom());
                    }
                }
            }
        }
    }
}
