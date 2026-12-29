//! Small illustrated backdrops for activity tiles. Only the theme and the
//! title determine a scene, even if the game isn't in the local library.
//! No artwork lookup, remote requests, animation or per-game image cache.
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, IntoElement, PathBuilder, Pixels, Styled as _, Window, canvas,
    fill, linear_color_stop, linear_gradient, point, size,
};

#[derive(Clone, Copy)]
pub(super) struct Scene {
    pub paper: Hsla,
    zenith: Hsla,
    horizon: Hsla,
    shadow: Hsla,
    light: Hsla,
    shape: Terrain,
}

#[derive(Clone, Copy)]
enum Terrain {
    Peaks,
    Towers,
    Forest,
}

impl Scene {
    pub fn new(title: &str, cx: &App) -> Self {
        let t = cx.theme();
        let (shape, sky, sun) = match super::person::seed(title) % 6 {
            0 => (Terrain::Forest, t.magenta, t.info),
            1 => (Terrain::Towers, t.magenta, t.primary),
            2 => (Terrain::Peaks, t.info, t.cyan),
            3 => (Terrain::Towers, t.info, t.cyan),
            4 => (Terrain::Peaks, t.primary, t.warning),
            _ => (Terrain::Forest, t.success, t.cyan),
        };
        let (dark, light) = if t.mode.is_dark() {
            (t.background, t.foreground)
        } else {
            (t.foreground, t.background)
        };
        Self {
            paper: t.secondary.blend(sky.opacity(0.13)),
            zenith: dark.blend(sky.opacity(0.46)),
            horizon: sky.blend(sun.opacity(0.79)),
            shadow: dark.blend(sky.opacity(0.09)),
            light: light.blend(sun.opacity(0.24)),
            shape,
        }
    }

    pub fn background(self) -> AnyElement {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let radius = cx.theme().radius_lg.min(bounds.size.height * 0.2);
                let sky = linear_gradient(
                    175.,
                    linear_color_stop(self.zenith, 0.),
                    linear_color_stop(self.horizon, 0.78),
                );
                window.paint_quad(fill(bounds, sky).corner_radii(radius));
                self.paint(bounds, radius, window);
                // Leave the text side of the card opaque, in both themes.
                let fade = linear_gradient(
                    90.,
                    linear_color_stop(self.paper, 0.39),
                    linear_color_stop(self.paper.opacity(0.), 0.83),
                );
                window.paint_quad(fill(bounds, fade).corner_radii(radius));
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn paint(self, b: Bounds<Pixels>, radius: Pixels, window: &mut Window) {
        let at = |x: f32, y: f32| point(b.left() + b.size.width * x, b.top() + b.size.height * y);
        let (x, y) = match self.shape {
            Terrain::Towers => (0.74, 0.47),
            Terrain::Peaks => (0.80, 0.42),
            Terrain::Forest => (0.77, 0.34),
        };
        for (scale, alpha) in [(0.32, 0.07), (0.245, 0.13), (0.18, 0.95)] {
            let r = b.size.height * scale;
            let bounds = Bounds::new(at(x, y) - point(r, r), size(r * 2., r * 2.));
            window.paint_quad(fill(bounds, self.light.opacity(alpha)).corner_radii(r));
        }
        // Draw the silhouettes back to front in normalized tile coordinates.
        // The bottom-right curve follows the tile's corner even when scaled.
        let mut layer = |points: &[(f32, f32)], alpha: f32| {
            let mut p = PathBuilder::fill();
            p.move_to(at(0.38, 1.));
            for &(x, y) in points {
                p.line_to(at(x, y));
            }
            p.line_to(point(b.right(), b.bottom() - radius));
            p.curve_to(point(b.right() - radius, b.bottom()), b.bottom_right());
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, self.shadow.opacity(alpha));
            }
        };
        match self.shape {
            Terrain::Peaks => {
                layer(
                    &[
                        (0.47, 0.64),
                        (0.61, 0.35),
                        (0.72, 0.64),
                        (0.75, 0.58),
                        (0.80, 0.66),
                        (0.89, 0.46),
                        (0.91, 0.48),
                        (0.96, 0.34),
                        (1., 0.47),
                    ],
                    0.31,
                );
                layer(
                    &[
                        (0.54, 0.46),
                        (0.62, 0.57),
                        (0.67, 0.55),
                        (0.76, 0.76),
                        (0.87, 0.62),
                        (0.91, 0.65),
                        (1., 0.50),
                    ],
                    0.53,
                );
                layer(
                    &[
                        (0.60, 0.67),
                        (0.64, 0.73),
                        (0.74, 0.85),
                        (0.79, 0.81),
                        (0.89, 0.78),
                        (0.97, 0.61),
                        (1., 0.59),
                    ],
                    0.91,
                );
            }
            Terrain::Towers => {
                layer(
                    &[
                        (0.45, 0.67),
                        (0.61, 0.67),
                        (0.61, 0.46),
                        (0.66, 0.46),
                        (0.66, 0.62),
                        (0.72, 0.62),
                        (0.72, 0.51),
                        (0.75, 0.51),
                        (0.75, 0.66),
                        (0.80, 0.66),
                        (0.80, 0.42),
                        (0.86, 0.42),
                        (0.86, 0.52),
                        (0.92, 0.52),
                        (0.92, 0.41),
                        (1., 0.41),
                    ],
                    0.42,
                );
                layer(
                    &[
                        (0.52, 0.55),
                        (0.62, 0.55),
                        (0.62, 0.72),
                        (0.68, 0.72),
                        (0.68, 0.58),
                        (0.72, 0.58),
                        (0.72, 0.79),
                        (0.79, 0.79),
                        (0.79, 0.59),
                        (0.84, 0.59),
                        (0.84, 0.30),
                        (0.855, 0.30),
                        (0.86, 0.13),
                        (0.865, 0.30),
                        (0.88, 0.30),
                        (0.88, 0.67),
                        (0.95, 0.67),
                        (0.95, 0.58),
                        (1., 0.58),
                    ],
                    0.77,
                );
                layer(
                    &[
                        (0.61, 0.78),
                        (0.72, 0.78),
                        (0.72, 0.91),
                        (0.81, 0.91),
                        (0.81, 0.73),
                        (0.90, 0.73),
                        (0.90, 0.54),
                        (0.935, 0.54),
                        (0.935, 0.82),
                        (1., 0.82),
                    ],
                    0.91,
                );
            }
            Terrain::Forest => {
                layer(
                    &[
                        (0.55, 0.27),
                        (0.69, 0.66),
                        (0.73, 0.52),
                        (0.77, 0.58),
                        (0.87, 0.33),
                        (1., 0.59),
                    ],
                    0.39,
                );
                layer(
                    &[
                        (0.60, 0.54),
                        (0.71, 0.67),
                        (0.79, 0.73),
                        (0.92, 0.52),
                        (1., 0.53),
                    ],
                    0.53,
                );
                layer(
                    &[
                        (0.54, 0.69),
                        (0.68, 0.79),
                        (0.81, 0.88),
                        (0.93, 0.71),
                        (1., 0.70),
                    ],
                    0.90,
                );
            }
        }
        self.details(b, window);
    }

    fn details(self, b: Bounds<Pixels>, window: &mut Window) {
        let at = |x: f32, y: f32| point(b.left() + b.size.width * x, b.top() + b.size.height * y);
        let mut p = PathBuilder::fill();
        let ink = match self.shape {
            Terrain::Towers => {
                for (x, y, n) in [(0.85, 0.36, 5), (0.912, 0.59, 3), (0.694, 0.63, 2)] {
                    for i in 0..n {
                        let y = y + i as f32 * 0.061;
                        p.move_to(at(x, y));
                        p.line_to(at(x + 0.015, y));
                        p.line_to(at(x + 0.015, y + 0.014));
                        p.line_to(at(x, y + 0.014));
                        p.close();
                    }
                }
                self.horizon
            }
            Terrain::Forest => {
                for (x, y, h) in [
                    (0.68, 0.84, 0.31),
                    (0.72, 0.86, 0.18),
                    (0.85, 0.84, 0.23),
                    (0.90, 0.83, 0.39),
                    (0.95, 0.81, 0.55),
                    (0.99, 0.79, 0.25),
                ] {
                    let w = h * 0.078;
                    p.move_to(at(x, y - h));
                    for side in [1., -1.] {
                        for step in 0..3 {
                            let level = if side > 0. { step } else { 2 - step };
                            let k = level as f32;
                            let y = y - h * (0.51 - 0.255 * k);
                            let outer = at(x + w * side * (0.62 + k * 0.19), y);
                            let inner = at(x + w * side * 0.28, y);
                            if side > 0. {
                                p.line_to(outer);
                                p.line_to(inner);
                            } else {
                                p.line_to(inner);
                                p.line_to(outer);
                            }
                        }
                    }
                    p.close();
                }
                self.shadow
            }
            Terrain::Peaks => {
                p.move_to(at(0.76, 0.765));
                p.curve_to(at(0.91, 1.), at(0.89, 0.85));
                p.line_to(at(0.80, 1.));
                p.curve_to(at(0.76, 0.765), at(0.87, 0.90));
                p.close();
                self.horizon.opacity(0.62)
            }
        };
        if let Ok(path) = p.build() {
            window.paint_path(path, ink);
        }
    }
}
