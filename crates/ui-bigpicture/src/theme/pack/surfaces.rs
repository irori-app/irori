//! Explicit optional colors for shared Big Screen controls.
use gpui_kit::Hsla;
use irori_packs::manifest::BigPicturePackConfig;
use irori_ui::style::{TEXT_CONTRAST, contrast};

use super::RgbTuple;
use crate::colors::{Colors, KeycapColors};
use crate::theme::Rgb;

pub(super) fn apply(
    colors: &mut Colors,
    bp: Option<&BigPicturePackConfig>,
    osk_rgb: RgbTuple,
    osk_key_foreground: Hsla,
    opacity: f32,
) {
    // Legacy packs without an explicit key or glass token keep the native styling.
    colors.pack_keys = bp
        .and_then(|b| b.osk_key.as_ref())
        .map(|_| keycap_colors(osk_rgb, osk_key_foreground));
    colors.pack_glass = bp
        .and_then(|b| b.glass_opacity)
        .map(|_| readable_glass_alpha(colors, opacity));
}

fn keycap_colors(color: RgbTuple, osk_key_foreground: Hsla) -> KeycapColors {
    let bg = Rgb([color.0, color.1, color.2]);
    let osk_key = bg.hsla();
    let text = osk_key_foreground.to_rgb();
    let mut fg = Rgb([text.r, text.g, text.b].map(|v| (v * 255.).round() as u8));
    if contrast(fg.hsla(), osk_key) < TEXT_CONTRAST {
        // Quantization can move a color just across the contrast threshold.
        fg = if contrast(gpui_kit::white(), osk_key) >= TEXT_CONTRAST {
            Rgb([255; 3])
        } else {
            Rgb([0; 3])
        };
    }

    // Move the hover fill away from the label once, outside the render loop.
    let darken = contrast(fg.hsla(), gpui_kit::black()) > contrast(osk_key, gpui_kit::black());
    let hover = Rgb(bg.0.map(|channel| {
        let v = f32::from(channel) * 0.87;
        if darken {
            v.floor() as u8
        } else {
            (v + 255. * 0.13).ceil() as u8
        }
    }));
    KeycapColors {
        fill: bg,
        text: fg,
        hover,
    }
}

// Test the worst backdrop for each label. On a dark sheet, white artwork
// produces the lightest composite. On a light sheet, black is the worst case.
// Keep the existing polarity as well as the ratio, so no intermediate shade
// can coincide with the label. Compute once at palette resolution.
fn readable_glass_alpha(colors: &Colors, requested: f32) -> u8 {
    let black = gpui_kit::black();
    let white = gpui_kit::white();
    let labels = [colors.foreground, colors.muted_foreground].map(|text| {
        let light_text = contrast(text, black) > contrast(colors.popover, black);
        (text, light_text, if light_text { white } else { black })
    });
    let readable = |alpha: u8| {
        let panel = colors.popover.opacity(f32::from(alpha) / 255.);
        labels.iter().all(|&(text, light, backdrop)| {
            let fill = backdrop.blend(panel);
            (contrast(text, black) > contrast(fill, black)) == light
                && contrast(text, fill) >= TEXT_CONTRAST
        })
    };
    let mut low = (requested.clamp(0., 1.) * 255.).round() as u8;
    if readable(low) {
        return low;
    }
    let mut high = 255;
    while high - low > 1 {
        let mid = low.midpoint(high);
        if readable(mid) {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}
