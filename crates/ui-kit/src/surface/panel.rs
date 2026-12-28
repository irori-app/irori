//! Optional desktop panel styling shared by cards and floating surfaces.
use crate::style::{TEXT_CONTRAST, contrast};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, px};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct PanelStyle {
    pub border: Option<f32>,
    pub opacity: Option<f32>,
    pub tint: Option<[u8; 4]>,
    pub blur: Option<f32>,
    pub opaque: bool,
}

#[derive(Clone, Copy, Default)]
struct Panel {
    border: Option<f32>,
    blur: Option<f32>,
    color: Option<Hsla>,
}
impl Global for Panel {}

impl PanelStyle {
    /// Resolve once on a palette or preference change, never in a drawing loop.
    pub fn apply(self, cx: &mut App) {
        let theme = cx.theme();
        let base = theme.popover;
        let ink = theme.popover_foreground;
        let opaque = self.opaque || crate::reduce_transparency(cx);
        let mut panel = Panel {
            border: self.border,
            blur: if opaque { None } else { self.blur },
            color: None,
        };
        if opaque {
            panel.color = Some(base);
        } else if self.tint.is_some() || self.opacity.is_some() {
            let tint = self.tint.map(|[r, g, b, a]| {
                Hsla::from(Rgba {
                    r: r as f32 / 255.,
                    g: g as f32 / 255.,
                    b: b as f32 / 255.,
                    a: 0.18 * a as f32 / 255.,
                })
            });
            let mut surface = tint.map_or(base, |t| base.blend(t));
            if contrast(surface, ink) < TEXT_CONTRAST {
                surface = base;
            }
            let min = self
                .opacity
                .unwrap_or(if theme.is_dark() { 0.88 } else { 0.92 })
                .clamp(0.3, 1.);
            let fill = (0..=70)
                .map(|n| surface.opacity((min + n as f32 * 0.01).min(1.)))
                .find(|c| {
                    [gpui_kit::white(), gpui_kit::black()]
                        .into_iter()
                        .all(|bg| contrast(bg.blend(*c), ink) >= TEXT_CONTRAST)
                })
                .unwrap_or(base);
            panel.color = Some(fill);
        }
        cx.set_global(panel);
    }
}

pub fn panel_border(cx: &App) -> Pixels {
    px(cx
        .try_global::<Panel>()
        .and_then(|p| p.border)
        .unwrap_or(1.)
        .clamp(0.5, 4.))
}

pub fn panel_fill(default: Hsla, cx: &App) -> Hsla {
    if crate::reduce_transparency(cx) {
        return cx.theme().popover;
    }
    cx.try_global::<Panel>()
        .and_then(|p| p.color)
        .unwrap_or(default)
}

pub fn panel_blur(cx: &App) -> Option<f32> {
    cx.try_global::<Panel>()?.blur
}
