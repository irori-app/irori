//! Optional desktop panel styling shared by cards and floating surfaces.
use crate::style::{TEXT_CONTRAST, contrast};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, px};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct PanelStyle {
    pub panel: Option<[u8; 4]>,
    pub cover_edge: Option<[u8; 4]>,
    pub border: Option<f32>,
    pub opacity: Option<f32>,
    pub tint: Option<[u8; 4]>,
    pub blur: Option<f32>,
    pub opaque: bool,
}

#[derive(Clone, Copy, Default)]
struct Panel {
    raised: Option<Hsla>,
    cover_edge: Option<Hsla>,
    border: Option<f32>,
    blur: Option<f32>,
    color: Option<Hsla>,
}
impl Global for Panel {}

fn hsla([r, g, b, a]: [u8; 4]) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: f32::from(a) / 255.,
    }
    .into()
}

impl PanelStyle {
    /// Resolve once on a palette or preference change, never in a drawing loop.
    pub fn apply(self, cx: &mut App) {
        let theme = cx.theme();
        let base = theme.popover;
        let ink = theme.popover_foreground;
        let opaque = self.opaque || crate::reduce_transparency(cx);
        // A tonal surface can sit over art. Flatten its alpha against the
        // backing theme once and keep the native fill for unreadable pairs.
        let raised = self
            .panel
            .map(hsla)
            .map(|c| theme.background.blend(c))
            .filter(|c| contrast(*c, theme.foreground) >= TEXT_CONTRAST);
        let mut panel = Panel {
            raised,
            cover_edge: self.cover_edge.map(hsla),
            border: self.border,
            blur: if opaque { None } else { self.blur },
            color: None,
        };
        if opaque {
            panel.color = Some(base);
        } else if self.tint.is_some() || self.opacity.is_some() {
            let tint = self.tint.map(hsla).map(|c| c.opacity(0.18));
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

/// Resting outline only. Focus, hover and selection have their own rings.
pub fn cover_edge(cx: &App) -> Option<Hsla> {
    cx.try_global::<Panel>()?.cover_edge
}

/// The panel token and secondary buttons are independent.
pub fn raised_fill(cx: &App) -> Hsla {
    cx.try_global::<Panel>()
        .and_then(|p| p.raised)
        .unwrap_or_else(|| cx.theme().secondary)
}
