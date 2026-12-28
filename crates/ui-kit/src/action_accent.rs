//! Opaque action fills for one view, independent of the window palette.
use super::{contrast, legible_towards};
use gpui_kit::component::{ActiveTheme as _, button::ButtonCustomVariant};
use gpui_kit::{App, Hsla, Rgba, black, white};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionColors {
    pub fill: Hsla,
    pub ink: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
}

impl ActionColors {
    /// The game's main button and its attached menu share a single fill.
    pub fn primary(art: Option<Self>, cx: &App) -> Self {
        art.unwrap_or_else(|| {
            let fill = cx.theme().primary;
            Self {
                fill,
                ink: cx.theme().primary_foreground,
                hover: fill.opacity(0.88),
                pressed: fill.opacity(0.76),
            }
        })
    }

    /// Leave the idle background transparent over the parent pill. A second
    /// fill introduces a seam around the rounded end of a split button.
    pub fn menu_variant(self, cx: &App) -> ButtonCustomVariant {
        ButtonCustomVariant::new(cx)
            .foreground(self.ink)
            .hover(self.hover)
            .active(self.pressed)
    }
}

pub struct ActionAccent {
    background: Hsla,
    cap: f32,
    boost: f32,
}

impl ActionAccent {
    pub fn new(background: Hsla, cap: Option<f32>, boost: f32) -> Self {
        Self {
            background,
            cap: cap.unwrap_or(1.).clamp(0., 1.),
            boost: boost.clamp(0., 1.),
        }
    }

    /// Match the palette's thresholds without building a palette, parsing
    /// strings or retaining textures. Use opaque interaction states, so the
    /// image behind the button can't wash out the text on hover.
    pub fn colors(&self, [r, g, b]: [u8; 3]) -> ActionColors {
        let mut tint = Hsla::from(Rgba {
            r: f32::from(r) / 255.,
            g: f32::from(g) / 255.,
            b: f32::from(b) / 255.,
            a: 1.,
        });
        tint.s = tint.s.min(self.cap);
        let (edge, ink) = if contrast(white(), self.background) > contrast(black(), self.background)
        {
            (white(), black())
        } else {
            (black(), white())
        };
        let ui = 3.08 + self.boost * 1.5;
        // Leave room for quantization when the GPU writes eight-bit channels.
        let text = 4.6 + self.boost * 2.5;
        // Keep the fill on the far side of the page from the label.
        // Along that direction, fill/ink = (fill/page) * (page/ink).
        // One search then satisfies both constraints even on mid-grey.
        let min = text.max(ui * contrast(self.background, ink));
        let safe = |color| legible_towards(color, &[ink], min, edge);
        let fill = safe(tint);
        let towards = if contrast(fill, edge) < 1.5 {
            ink
        } else {
            edge
        };
        let hover = safe(fill.blend(towards.opacity(0.10)));
        let pressed = safe(fill.blend(towards.opacity(0.20)));
        ActionColors {
            fill,
            ink,
            hover,
            pressed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_accent_stays_legible_after_quantization() {
        let quantize = |c: Hsla| {
            let rgb = c.to_rgb();
            let byte = |v: f32| (v * 255.).round() / 255.;
            Hsla::from(Rgba {
                r: byte(rgb.r),
                g: byte(rgb.g),
                b: byte(rgb.b),
                a: 1.,
            })
        };
        for background in [black(), white(), gpui_kit::rgb(0x777777).into()] {
            for boost in [0., 0.5, 1.] {
                let accent = ActionAccent {
                    background,
                    cap: 1.,
                    boost,
                };
                for r in (0..=255).step_by(51) {
                    for g in (0..=255).step_by(51) {
                        for b in (0..=255).step_by(51) {
                            let c = accent.colors([r, g, b]);
                            for state in [c.fill, c.hover, c.pressed] {
                                assert_eq!(state.a, 1.);
                                assert!(
                                    contrast(quantize(state), c.ink) >= 4.5 + boost * 2.5,
                                    "{c:?}"
                                );
                                assert!(
                                    contrast(quantize(state), background) >= 3. + boost * 1.5,
                                    "{c:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
