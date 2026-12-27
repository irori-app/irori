//! One snapshot per drawer placement. GPUI and Wayland outputs are already
//! logical. Only native device rectangles cross the DPI boundary.

use gpui_kit::{App, Bounds, DevicePixels, DisplayId, Pixels, point, px, size};
use irori_core::settings::OverlaySide;
use irori_services::game_window::WindowRect;

use super::render::DRAWER_WIDTH_REM;

const DEFAULT_REM_PX: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DisplayMetrics {
    pub id: Option<DisplayId>,
    pub bounds: Bounds<Pixels>,
    pub scale_factor: f32,
}

impl DisplayMetrics {
    pub fn initial(cx: &App) -> Self {
        // No output requested until the compositor has placed the surface.
        let bounds = cx
            .primary_display()
            .map(|d| d.visible_bounds())
            .or_else(|| cx.displays().first().map(|d| d.visible_bounds()))
            .unwrap_or_else(|| Bounds::new(Default::default(), size(px(1280.), px(720.))));
        Self {
            id: None,
            bounds,
            scale_factor: 1.,
        }
    }

    pub fn native(rect: WindowRect, scale_factor: f32) -> Self {
        let bounds = Bounds::<DevicePixels>::new(
            point(rect.x.into(), rect.y.into()),
            size(rect.width.into(), rect.height.into()),
        )
        .to_pixels(scale_factor);
        Self {
            id: None,
            bounds,
            scale_factor,
        }
    }

    pub fn drawer(self, side: OverlaySide) -> Bounds<Pixels> {
        let screen = self.bounds;
        let width = px(DRAWER_WIDTH_REM * DEFAULT_REM_PX).min(screen.size.width);
        let x = match side {
            OverlaySide::Left => screen.origin.x,
            OverlaySide::Right | OverlaySide::Center => screen.right() - width,
        };
        Bounds::new(point(x, screen.origin.y), size(width, screen.size.height))
    }

    pub fn native_drawer(self, side: OverlaySide) -> WindowRect {
        rect(self.drawer(side), self.scale_factor)
    }
}

fn rect(bounds: Bounds<Pixels>, scale: f32) -> WindowRect {
    let device = bounds.to_device_pixels(scale);
    WindowRect {
        x: device.origin.x.0,
        y: device.origin.y.0,
        width: device.size.width.into(),
        height: device.size.height.into(),
    }
}

/// Only bind a layer to a connected output. With no primary on Wayland the
/// compositor chooses, so the first known size is only a provisional hint.
pub(super) fn resolve(
    outputs: &[DisplayMetrics],
    game: Option<WindowRect>,
    surface: Option<DisplayId>,
    primary: Option<DisplayId>,
) -> Option<DisplayMetrics> {
    let by_id = |id| outputs.iter().find(|d| d.id == Some(id));
    game.and_then(|window| {
        let bounds: Vec<_> = outputs.iter().map(|d| rect(d.bounds, 1.)).collect();
        outputs.get(window.output(&bounds)?)
    })
    .or_else(|| surface.and_then(by_id))
    .or_else(|| primary.and_then(by_id))
    .copied()
    .or_else(|| match outputs {
        [only] => Some(*only),
        [hint, ..] if surface.is_some() => Some(DisplayMetrics { id: None, ..*hint }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn leaves_initial_output_to_the_compositor(cx: &mut gpui_kit::TestAppContext) {
        let hint = cx.read(DisplayMetrics::initial);
        assert_eq!(hint.id, None);
        assert_eq!(hint.bounds.size, size(px(1920.), px(1080.)));
    }

    #[test]
    fn keeps_fixed_width_and_signed_offsets_through_one_dpi_conversion() {
        for (width, height) in [
            (1280, 720),
            (1280, 800),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (5120, 1440),
        ] {
            for scale in [1., 1.25, 1.5] {
                let screen = WindowRect {
                    x: -(width as i32),
                    y: -300,
                    width,
                    height,
                };
                let metrics = DisplayMetrics::native(screen, scale);
                let left = metrics.native_drawer(OverlaySide::Left);
                let right = metrics.native_drawer(OverlaySide::Right);
                assert_eq!((left.x, left.y, left.height), (screen.x, screen.y, height));
                assert_eq!(left.width, (480. * scale) as u32);
                assert_eq!(
                    right,
                    WindowRect {
                        x: -(left.width as i32),
                        ..left
                    }
                );
                assert_eq!(metrics.native_drawer(OverlaySide::Center), right);
            }
        }
    }

    #[test]
    fn output_resolution_ignores_removed_displays_and_ambiguous_game_bounds() {
        let first = WindowRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left = WindowRect {
            x: -1280,
            y: 100,
            width: 1280,
            height: 720,
        };
        let a = DisplayMetrics {
            id: Some(1.into()),
            ..DisplayMetrics::native(first, 1.)
        };
        let b = DisplayMetrics {
            id: Some(2.into()),
            ..DisplayMetrics::native(left, 1.)
        };
        let outputs = [a, b];
        assert_eq!(resolve(&outputs, Some(left), a.id, a.id), Some(b));
        let tie = WindowRect { x: -640, ..left };
        assert_eq!(resolve(&outputs, Some(tie), b.id, a.id), Some(b));
        assert_eq!(resolve(&[a], Some(left), b.id, a.id), Some(a));
        assert_eq!(resolve(&outputs, None, None, None), None);
        let removed = Some(DisplayId::new(3));
        assert_eq!(resolve(&outputs, None, removed, None).unwrap().id, None);
        assert_eq!(resolve(&[a], None, removed, None), Some(a));
        assert_eq!(resolve(&[], Some(left), b.id, a.id), None);
        let narrow = WindowRect { width: 320, ..left };
        assert_eq!(
            DisplayMetrics::native(narrow, 1.).native_drawer(OverlaySide::Right),
            narrow
        );
    }
}
