//! Map the desktop document to backend-free visual primitives.
use super::scenes::{Art, Style, Tone, Widget};
use gpui_kit::{AnyElement, Hsla};
use irori_ui_kit::components::studio_art as kit;
pub use kit::{ART, sample};
pub fn finish(child: AnyElement, style: Style, accent: Hsla, scale: f32) -> AnyElement {
    if !style.framed() {
        return child;
    }

    let bg = match style.tone.unwrap_or_default() {
        Tone::Plain => None,
        Tone::Subtle => Some(accent.opacity(0.065)),
        Tone::Accent => Some(accent.opacity(0.18)),
        Tone::Ink => Some(gpui_kit::black().opacity(0.12)),
    };
    kit::frame(child, bg, accent, style.rounding, style.stroke, scale)
}
pub fn decoration(style: Style, accent: Hsla, scale: f32) -> Option<AnyElement> {
    Some(match style.art.unwrap_or_default() {
        Art::None => return None,
        Art::Dawn => kit::banner(0),
        Art::Tide => kit::banner(1),
        Art::Summit => kit::banner(2),
        other => kit::motif(other == Art::Dots, accent, scale),
    })
}
pub fn widget_title(kind: Widget) -> gpui_kit::SharedString {
    use crate::i18n::t;
    if let Some(slot) = kind.slot() {
        return format!("{} · {}", t("settings.addons.extensions"), slot + 1).into();
    }
    t(match kind {
        Widget::Developer => "game.details.developer",
        Widget::Publisher => "game.details.publisher",
        Widget::Description => "game.info.tab_about",
        Widget::Store => "game.info.launcher",
        _ => "game.info.playtime",
    })
}

pub fn tile(kind: Widget, value: gpui_kit::SharedString, scale: f32) -> AnyElement {
    kit::tile(widget_title(kind), value, scale)
}
