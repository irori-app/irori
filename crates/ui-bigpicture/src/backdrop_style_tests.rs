use gpui_kit::Rgba;
use irori_packs::manifest::WallpaperSpec;
use irori_ui::art::AmbientBlur;
use irori_ui::style::{TEXT_CONTRAST, contrast};

use super::*;

fn srgb([r, g, b]: [u8; 3]) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

fn composited_top(tone: [u8; 3], bg: Hsla, opacity: f32, veil: f32) -> Hsla {
    let mix = |a: f32, b: f32, w: f32| a * w + b * (1.0 - w);
    let (t, b) = (srgb(tone).to_rgb(), bg.to_rgb());
    let w = opacity * (1.0 - veil);
    Rgba {
        r: mix(t.r, b.r, w),
        g: mix(t.g, b.g, w),
        b: mix(t.b, b.b, w),
        a: 1.0,
    }
    .into()
}

#[test]
fn blur_parsing_and_pack_mapping_handle_all_modes_and_edges() {
    assert_eq!(BackdropBlur::from_pref(None), BackdropBlur::Auto);
    assert_eq!(BackdropBlur::from_pref(Some("")), BackdropBlur::Auto);
    assert_eq!(BackdropBlur::from_pref(Some("auto")), BackdropBlur::Auto);
    assert_eq!(BackdropBlur::from_pref(Some("OFF")), BackdropBlur::Off);
    assert_eq!(
        BackdropBlur::from_pref(Some("standard")),
        BackdropBlur::Standard
    );
    assert_eq!(BackdropBlur::from_pref(Some("soft")), BackdropBlur::Soft);
    assert_eq!(
        BackdropBlur::from_pref(Some("unknown_future")),
        BackdropBlur::Auto
    );

    assert_eq!(BackdropBlur::Auto.to_pref(), None);
    assert_eq!(BackdropBlur::Off.to_pref().as_deref(), Some("off"));
    assert_eq!(
        BackdropBlur::Standard.to_pref().as_deref(),
        Some("standard")
    );
    assert_eq!(BackdropBlur::Soft.to_pref().as_deref(), Some("soft"));

    assert_eq!(BackdropBlur::from_pack_blur_px(0.0), BackdropBlur::Off);
    assert_eq!(BackdropBlur::from_pack_blur_px(0.5), BackdropBlur::Off);
    assert_eq!(BackdropBlur::from_pack_blur_px(1.0), BackdropBlur::Standard);
    assert_eq!(
        BackdropBlur::from_pack_blur_px(16.0),
        BackdropBlur::Standard
    );
    assert_eq!(BackdropBlur::from_pack_blur_px(24.0), BackdropBlur::Soft);
    assert_eq!(
        BackdropBlur::from_pack_blur_px(f32::NAN),
        BackdropBlur::Auto
    );

    assert_eq!(pack_dim_to_opacity_pct(0.0), Some(100));
    assert_eq!(pack_dim_to_opacity_pct(0.45), Some(55));
    assert_eq!(pack_dim_to_opacity_pct(0.95), Some(5));
    assert_eq!(pack_dim_to_opacity_pct(1.5), Some(5));
    assert_eq!(pack_dim_to_opacity_pct(f32::INFINITY), None);

    assert_eq!(
        pack_game_art_params(Some(&WallpaperSpec::GameArt {
            blur_px: Some(20.0),
            dim: Some(0.3)
        })),
        Some((Some(20.0), Some(0.3)))
    );
    assert_eq!(
        pack_game_art_params(Some(&WallpaperSpec::Solid { color: None })),
        None
    );
}

#[test]
fn auto_mode_preserves_existing_per_view_defaults() {
    let bg = srgb([15; 3]);
    let inks = [srgb([250; 3]), srgb([161; 3])];
    let dark_tones = Some([[0; 3], [50, 50, 60]]);

    let home = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::Home,
        user_blur: BackdropBlur::Auto,
        user_opacity: None,
        pack_game_art: None,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: dark_tones,
    });
    assert_eq!(home.source, BackdropArtSource::Crisp);
    assert!((home.image_opacity - 1.0).abs() < 1e-4);
    assert!((home.fallback_opacity - 0.8).abs() < 1e-4);
    assert_eq!(home.veil_opacity, 0.0);
    assert_eq!(home.tint_opacity, 0.0);

    let library = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::Library,
        user_blur: BackdropBlur::Auto,
        user_opacity: None,
        pack_game_art: None,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: dark_tones,
    });
    assert_eq!(
        library.source,
        BackdropArtSource::Ambient(AmbientBlur::Standard)
    );
    assert!((library.image_opacity - ART_OPACITY).abs() < 1e-4);
    assert!((library.veil_opacity - VEIL).abs() < 1e-4);
    assert!((library.tint_opacity - AMBIENT_TINT_OPACITY).abs() < 1e-4);

    let details = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::GameDetails { subview: false },
        user_blur: BackdropBlur::Auto,
        user_opacity: None,
        pack_game_art: None,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: dark_tones,
    });
    assert_eq!(details.source, BackdropArtSource::Crisp);
    assert!((details.image_opacity - 1.0).abs() < 1e-4);
    assert!((details.fallback_opacity - 0.75).abs() < 1e-4);
    assert_eq!(details.veil_opacity, 0.0);
}

#[test]
fn explicit_blur_and_opacity_unify_home_library_and_game_details() {
    let bg = srgb([15; 3]);
    let inks = [srgb([250; 3]), srgb([161; 3])];
    let dark_tones = Some([[0; 3], [40, 40, 50]]);

    for view in [
        BackdropViewKind::Home,
        BackdropViewKind::Library,
        BackdropViewKind::GameDetails { subview: false },
        BackdropViewKind::GameDetails { subview: true },
    ] {
        let soft_half = resolve_backdrop_art(&BackdropArtInputs {
            view,
            user_blur: BackdropBlur::Soft,
            user_opacity: Some(50),
            pack_game_art: None,
            reduce_transparency: false,
            bg,
            inks: &inks,
            tones: dark_tones,
        });
        assert_eq!(
            soft_half.source,
            BackdropArtSource::Ambient(AmbientBlur::Soft)
        );
        assert!((soft_half.image_opacity - 0.5).abs() < 1e-4, "{view:?}");
        assert!((soft_half.fallback_opacity - 0.5).abs() < 1e-4, "{view:?}");
        assert!(soft_half.tint_opacity > 0.0, "{view:?}");

        let crisp_zero = resolve_backdrop_art(&BackdropArtInputs {
            view,
            user_blur: BackdropBlur::Off,
            user_opacity: Some(0),
            pack_game_art: None,
            reduce_transparency: false,
            bg,
            inks: &inks,
            tones: dark_tones,
        });
        assert_eq!(crisp_zero.source, BackdropArtSource::Crisp);
        assert_eq!(crisp_zero.image_opacity, 0.0);
        assert_eq!(crisp_zero.veil_opacity, 0.0);
        assert_eq!(crisp_zero.tint_opacity, 0.0);
    }
}

#[test]
fn library_wcag_clamp_and_reduce_transparency_hold_legible_even_at_100_percent() {
    let bg = srgb([15; 3]);
    let inks = [srgb([250; 3]), srgb([161; 3])];
    let bright_tones = Some([[220; 3], [255; 3]]);

    let lib = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::Library,
        user_blur: BackdropBlur::Off,
        user_opacity: Some(100),
        pack_game_art: None,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: bright_tones,
    });
    assert_eq!(lib.source, BackdropArtSource::Crisp);
    assert!(lib.image_opacity < 1.0);
    for ink in inks {
        assert!(
            contrast(
                ink,
                composited_top([255; 3], bg, lib.image_opacity, lib.veil_opacity)
            ) >= TEXT_CONTRAST
        );
    }

    // Reduce transparency enforces the veil floor on all views.
    for view in [
        BackdropViewKind::Home,
        BackdropViewKind::Library,
        BackdropViewKind::GameDetails { subview: false },
    ] {
        let rt = resolve_backdrop_art(&BackdropArtInputs {
            view,
            user_blur: BackdropBlur::Standard,
            user_opacity: Some(80),
            pack_game_art: None,
            reduce_transparency: true,
            bg,
            inks: &inks,
            tones: Some([[0; 3], [40; 3]]),
        });
        assert!(
            rt.veil_opacity >= REDUCE_TRANSPARENCY_VEIL - 1e-4,
            "{view:?}: {}",
            rt.veil_opacity
        );
    }
}

#[test]
fn user_controls_override_pack_game_art_defaults() {
    let bg = srgb([15; 3]);
    let inks = [srgb([250; 3]), srgb([161; 3])];
    let pack = Some((Some(28.0), Some(0.40))); // Soft blur + 60% opacity

    // Auto user prefs defer to pack GameArt defaults on Home.
    let from_pack = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::Home,
        user_blur: BackdropBlur::Auto,
        user_opacity: None,
        pack_game_art: pack,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: None,
    });
    assert_eq!(
        from_pack.source,
        BackdropArtSource::Ambient(AmbientBlur::Soft)
    );
    assert!((from_pack.image_opacity - 0.60).abs() < 1e-4);

    // Explicit user prefs override pack GameArt defaults.
    let from_user = resolve_backdrop_art(&BackdropArtInputs {
        view: BackdropViewKind::Home,
        user_blur: BackdropBlur::Off,
        user_opacity: Some(90),
        pack_game_art: pack,
        reduce_transparency: false,
        bg,
        inks: &inks,
        tones: None,
    });
    assert_eq!(from_user.source, BackdropArtSource::Crisp);
    assert!((from_user.image_opacity - 0.90).abs() < 1e-4);
}
