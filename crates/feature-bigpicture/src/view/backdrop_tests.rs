use super::*;
use gpui_kit::Rgba;
use irori_ui::style::{TEXT_CONTRAST, contrast};
use irori_ui_bigpicture::backdrop_style::{ART_OPACITY, VEIL, art_opacity};

fn srgb([r, g, b]: [u8; 3]) -> Hsla {
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    }
    .into()
}

/// The colour at the top of the screen: `tone` at `opacity` over `bg`,
/// then the veil.
fn top(tone: [u8; 3], bg: Hsla, opacity: f32) -> Hsla {
    let mix = |a: f32, b: f32, w: f32| a * w + b * (1. - w);
    let (t, b) = (srgb(tone).to_rgb(), bg.to_rgb());
    let w = opacity * (1. - VEIL);
    Rgba {
        r: mix(t.r, b.r, w),
        g: mix(t.g, b.g, w),
        b: mix(t.b, b.b, w),
        a: 1.,
    }
    .into()
}

#[test]
fn light_art_is_held_back_until_the_top_bar_reads() {
    // A dark Big Picture theme over white art.
    let (bg, inks) = (srgb([15; 3]), [srgb([250; 3]), srgb([161; 3])]);
    let tones = Some([[220; 3], [255; 3]]);
    let opacity = art_opacity(bg, &inks, tones);
    assert!(opacity > 0. && opacity < ART_OPACITY, "{opacity}");
    for ink in inks {
        assert!(contrast(ink, top([255; 3], bg, opacity)) >= TEXT_CONTRAST);
    }
    // Shown at the full opacity, the clock wouldn't read.
    assert!(contrast(inks[0], top([255; 3], bg, ART_OPACITY)) < TEXT_CONTRAST);
}

#[test]
fn dark_art_shows_fully_and_nothing_shows_more() {
    let (bg, inks) = (srgb([15; 3]), [srgb([250; 3]), srgb([161; 3])]);
    let dark = art_opacity(bg, &inks, Some([[0; 3], [60, 50, 70]]));
    assert!((dark - ART_OPACITY).abs() < 1e-4, "{dark}");
    for tones in [None, Some([[0; 3], [255; 3]]), Some([[128; 3], [200; 3]])] {
        let o = art_opacity(bg, &inks, tones);
        assert!((0. ..=ART_OPACITY + 1e-4).contains(&o), "{tones:?}: {o}");
    }
    // Art not measured yet is taken at its worst.
    assert!(
        art_opacity(bg, &inks, None) <= art_opacity(bg, &inks, Some([[220; 3], [255; 3]])) + 1e-4
    );
}

#[test]
fn a_light_theme_holds_dark_art_back() {
    let (bg, inks) = (srgb([250; 3]), [srgb([20; 3]), srgb([100; 3])]);
    let opacity = art_opacity(bg, &inks, Some([[0; 3], [30; 3]]));
    assert!(opacity < ART_OPACITY);
    for ink in inks {
        assert!(contrast(ink, top([0; 3], bg, opacity)) >= TEXT_CONTRAST);
    }
}

#[test]
fn semi_transparent_or_missing_art_always_paints_layer_background() {
    // Opaque art with paint_bg=false can skip the redundant fill.
    assert!(!should_paint_layer_bg(false, true, 1.0));
    // Semi-transparent, zero-opacity, or missing art must paint c.background so
    // any previous crossfade layer beneath it cannot bleed through.
    assert!(should_paint_layer_bg(false, true, 0.5));
    assert!(should_paint_layer_bg(false, true, 0.0));
    assert!(should_paint_layer_bg(false, false, 1.0));
    assert!(should_paint_layer_bg(true, true, 1.0));
}

#[test]
fn crossfade_waits_for_art_and_finishes_in_one_standard_interval() {
    let start = Instant::now();
    let mut blend = HeroBlend {
        outgoing: Arc::new(GameInfo::default()),
        started: None,
    };
    assert_eq!(blend.opacity(true, start), 0.0);
    assert!(blend.started.is_none());
    let ready = start + STANDARD * 5;
    assert_eq!(blend.opacity(false, ready), 0.0);
    assert!((blend.opacity(false, ready + STANDARD / 2) - 0.5).abs() < 0.001);
    assert_eq!(blend.opacity(false, ready + STANDARD), 1.0);
    assert_eq!(blend.opacity(false, ready + STANDARD * 3), 1.0);
}
