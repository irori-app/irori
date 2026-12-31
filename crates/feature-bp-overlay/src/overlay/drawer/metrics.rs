//! One snapshot per drawer placement. GPUI and Wayland outputs are already
//! logical. Only native device rectangles cross the DPI boundary.

#[cfg(any(target_os = "linux", test))]
use gpui_kit::DevicePixels;
use gpui_kit::{App, Bounds, DisplayId, Pixels, point, px, size};
use irori_services::game_window::WindowRect;
use irori_settings_schema::settings::OverlaySide;

const DRAWER_WIDTH_REM: f32 = 30.;
const BASE_REM_PX: f32 = 16.;
const BASE_HEIGHT_PX: f32 = 1240.;
pub(super) const COMPACT_HEIGHT_REM: f32 = 32.;

pub(super) fn base_rem(cx: &App) -> Pixels {
    irori_ui::theme::unzoomed_font_size(cx).unwrap_or(px(BASE_REM_PX))
}

/// GPUI already applies DPI. Keep the preferred size up to 1240 logical
/// pixels and grow to twice that size on tall outputs. Leave at least 32 rem
/// for the keyboard and chrome where possible, even with enlarged text.
pub(super) fn drawer_rem(logical_height: Pixels, base: Pixels) -> Pixels {
    let zoom = (f32::from(logical_height) / BASE_HEIGHT_PX).clamp(1., 2.);
    let limit = (logical_height / COMPACT_HEIGHT_REM).clamp(px(BASE_REM_PX), px(BASE_REM_PX * 2.));
    (base * zoom).clamp(px(12.), limit)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DisplayMetrics {
    pub id: Option<DisplayId>,
    pub bounds: Bounds<Pixels>,
    pub scale_factor: f32,
    pub base_rem: Pixels,
}

impl DisplayMetrics {
    pub fn initial(cx: &App) -> Self {
        // No output requested until the compositor has placed the surface.
        // In-game overlays span the full output (`exclusive_zone: -1` on
        // Wayland), so size against full display bounds rather than desktop
        // work-area `visible_bounds`.
        let bounds = cx
            .primary_display()
            .map(|d| d.bounds())
            .or_else(|| cx.displays().first().map(|d| d.bounds()))
            .unwrap_or_else(|| Bounds::new(Default::default(), size(px(1280.), px(720.))));
        Self {
            id: None,
            bounds,
            scale_factor: 1.,
            base_rem: base_rem(cx),
        }
    }
}

#[cfg(any(target_os = "linux", test))]
impl DisplayMetrics {
    // RandR supplies physical output rectangles without a GPUI display identity.

    pub fn native(rect: WindowRect, scale_factor: f32, base_rem: Pixels) -> Self {
        let bounds = Bounds::<DevicePixels>::new(
            point(rect.x.into(), rect.y.into()),
            size(rect.width.into(), rect.height.into()),
        )
        .to_pixels(scale_factor);
        Self {
            id: None,
            bounds,
            scale_factor,
            base_rem,
        }
    }
}

impl DisplayMetrics {
    // Both platforms dock the drawer using logical coordinates.

    pub fn native_bounds(self) -> WindowRect {
        rect(self.bounds, self.scale_factor)
    }

    pub fn rem(self) -> Pixels {
        drawer_rem(self.bounds.size.height, self.base_rem)
    }

    pub fn drawer(self, side: OverlaySide) -> Bounds<Pixels> {
        let screen = self.bounds;
        let width = (self.rem() * DRAWER_WIDTH_REM).min(screen.size.width);
        let x = match side {
            OverlaySide::Left => screen.origin.x,
            OverlaySide::Right | OverlaySide::Center => screen.right() - width,
        };
        Bounds::new(point(x, screen.origin.y), size(width, screen.size.height))
    }

    pub fn native_drawer(self, side: OverlaySide) -> WindowRect {
        let mut drawer = rect(self.drawer(side), self.scale_factor);
        // Round the width once, then dock. Rounding each edge independently
        // can leave a pixel outside the output at fractional DPI.
        if side != OverlaySide::Left {
            let screen = self.native_bounds();
            drawer.x = screen
                .x
                .saturating_add_unsigned(screen.width.saturating_sub(drawer.width));
        }
        drawer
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
#[cfg(any(target_os = "linux", test))]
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
    fn scales_with_logical_height_and_keeps_signed_offsets_through_one_dpi_conversion() {
        for (width, height, widths) in [
            (1280, 720, [480, 600, 720]),
            (1280, 800, [480, 600, 720]),
            (1920, 1080, [480, 600, 720]),
            (2560, 1440, [557, 600, 720]),
            (3440, 1440, [557, 600, 720]),
            (5120, 1440, [557, 600, 720]),
            (3840, 2160, [836, 836, 836]),
            (7680, 4320, [960, 1200, 1440]),
        ] {
            for (scale, expected) in [1., 1.25, 1.5].into_iter().zip(widths) {
                let screen = WindowRect {
                    x: -(width as i32),
                    y: -300,
                    width,
                    height,
                };
                let metrics = DisplayMetrics::native(screen, scale, px(16.));
                let left = metrics.native_drawer(OverlaySide::Left);
                let right = metrics.native_drawer(OverlaySide::Right);
                assert_eq!((left.x, left.y, left.height), (screen.x, screen.y, height));
                assert_eq!(left.width, expected, "{width}x{height} at {scale}");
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
    fn respects_text_size_within_handheld_and_large_display_limits() {
        assert_eq!(drawer_rem(px(1080.), px(12.)), px(12.));
        assert_eq!(drawer_rem(px(1080.), px(20.)), px(20.));
        assert_eq!(drawer_rem(px(480.), px(24.)), px(16.));
        assert_eq!(drawer_rem(px(2160.), px(24.)), px(32.));

        // 19 px * 30 rem * 125% is 712.5 device pixels. The right edge
        // must still land exactly at the edge of the display.
        let output = WindowRect {
            x: 100,
            y: -300,
            width: 1920,
            height: 1080,
        };
        let metrics = DisplayMetrics::native(output, 1.25, px(19.));
        let right = metrics.native_drawer(OverlaySide::Right);
        assert_eq!(right.width, 713);
        assert_eq!(right.x + right.width as i32, 2020);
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
            ..DisplayMetrics::native(first, 1., px(16.))
        };
        let b = DisplayMetrics {
            id: Some(2.into()),
            ..DisplayMetrics::native(left, 1., px(16.))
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
            DisplayMetrics::native(narrow, 1., px(16.)).native_drawer(OverlaySide::Right),
            narrow
        );
    }
}
