use std::path::Path;

use super::super::tests::{open_with_backend, start_backend, wait_for};
use super::*;
use gpui_kit::{AnyWindowHandle, AppContext as _, Rgba, TestAppContext, VisualTestContext};
use irori_ui::gamepad;
use irori_ui::style::{TEXT_CONTRAST, contrast};
use irori_ui_bigpicture::backdrop_fit::{BackdropFit, wide_art_height_share};
use irori_ui_bigpicture::backdrop_style::{ART_OPACITY, VEIL, art_opacity};
use irori_ui_bigpicture::model::GameAction;
use irori_ui_bigpicture::types::EditorRow;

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

/// Height of the band wide art is drawn in, as a share of the window's, or
/// `None` when the art fills the screen.
fn wide_band_share(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Option<f32> {
    let screen = cx
        .update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
            visible_size(w)
        })
        .expect("draw");
    let band = VisualTestContext::from_window(handle, cx).debug_bounds("bp-wide-backdrop")?;
    Some(f32::from(band.size.height) / f32::from(screen.height))
}

fn game_with_background(dir: &Path, name: &str, width: u32, height: u32) -> Arc<GameInfo> {
    let art = dir.join(format!("{name}.png"));
    image::RgbImage::new(width, height)
        .save(&art)
        .expect("write art");
    Arc::new(GameInfo {
        app_name: name.into(),
        art_background: Some(art.to_string_lossy().into_owned()),
        ..GameInfo::default()
    })
}

#[gpui_kit::test]
fn only_wide_art_leaves_the_lower_edge_free_and_stays_put_while_the_next_loads(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (handle, view) = open_with_backend(cx, start_backend());
    let hero = game_with_background(dir.path(), "hero", 1920, 620);
    let wallpaper = game_with_background(dir.path(), "wallpaper", 1920, 1080);
    view.update(cx, |v, _| v.look.backdrop_fit = BackdropFit::Balanced);
    let show = |game: &Arc<GameInfo>, cx: &mut TestAppContext| {
        view.update(cx, |v, cx| {
            v.hero = Some(game.clone());
            v.hero_blend = None;
            cx.notify();
        });
        // The first frame asks for the art, which tells its shape.
        let _ = wide_band_share(handle, cx);
        let url = game.hero_art().expect("art").to_owned();
        wait_for(cx, |cx| irori_ui::art::cached_aspect(&url, cx).is_some());
    };

    show(&wallpaper, cx);
    assert_eq!(wide_band_share(handle, cx), None);

    show(&hero, cx);
    let screen = cx
        .update_window(handle, |_, w, _| hero_size_px(w))
        .expect("window");
    let expected = wide_art_height_share(
        BackdropFit::Balanced,
        Some(620.0 / 1920.0),
        (screen.0 as f32, screen.1 as f32),
    );
    let drawn = wide_band_share(handle, cx).expect("a band for wide art");
    assert!(
        (drawn - expected.expect("wide art")).abs() < 0.01,
        "{drawn}"
    );

    // The next game's art isn't there yet: the current one keeps its place.
    let next = game_with_background(dir.path(), "next", 1600, 900);
    view.update(cx, |v, cx| {
        v.replace_hero(Some(next));
        cx.notify();
    });
    let during = wide_band_share(handle, cx).expect("still drawn");
    assert!((during - drawn).abs() < 0.01, "{during}");
}

#[gpui_kit::test]
fn the_fit_row_previews_wide_art_and_saves_the_choice(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (handle, view) = open_with_backend(cx, start_backend());
    let hero = game_with_background(dir.path(), "hero", 1920, 620);
    let url = hero.hero_art().expect("art").to_owned();
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| v.open_editor(cx))
    })
    .expect("open editor");
    view.update(cx, |v, _| {
        v.hero = Some(hero);
        v.hero_blend = None;
        let editor = v.look.editor.as_mut().expect("editor");
        let row = |r: &EditorRow| *r == EditorRow::BackdropFit;
        editor.ix = editor.rows().iter().position(row).expect("fit row");
    });
    let _ = wide_band_share(handle, cx);
    wait_for(cx, |cx| irori_ui::art::cached_aspect(&url, cx).is_some());
    assert_eq!(wide_band_share(handle, cx), None, "fills by default");

    // Moving through the choices shows them; Back leaves things as they were.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    let balanced = wide_band_share(handle, cx).expect("a band for balanced art");
    cx.dispatch_action(handle, gamepad::Right);
    let whole = wide_band_share(handle, cx).expect("a band for whole art");
    assert!(whole < balanced, "{whole} {balanced}");
    cx.dispatch_action(handle, gamepad::Back);
    assert_eq!(wide_band_share(handle, cx), None);

    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Back);
    wait_for(cx, |cx| {
        let prefs = &irori_ui::backend(cx).settings.app().big_picture;
        prefs.backdrop_fit.as_deref() == Some("balanced")
    });
    assert_eq!(wide_band_share(handle, cx), Some(balanced));
}

#[gpui_kit::test]
fn the_launch_splash_follows_the_chosen_fit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (handle, view) = open_with_backend(cx, start_backend());
    let hero = game_with_background(dir.path(), "hero", 1920, 620);
    let wallpaper = game_with_background(dir.path(), "wallpaper", 1920, 1080);
    let url = hero.hero_art().expect("art").to_owned();
    view.update(cx, |v, _| v.hero = Some(hero.clone()));
    let _ = wide_band_share(handle, cx);
    wait_for(cx, |cx| irori_ui::art::cached_aspect(&url, cx).is_some());

    // Only the splash has wide art, so the band can't come from the screen
    // behind it.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.hero = Some(wallpaper);
            v.hero_blend = None;
            v.look.backdrop_fit = BackdropFit::Balanced;
            let id = irori_core::GameId::new(irori_core::Runner::Gog, "a");
            let game = v.find_game(&id).expect("game").clone();
            v.run_game_action(GameAction::Play, game, None, false, window, cx);
        });
    })
    .expect("play");
    let show = |fit, cx: &mut TestAppContext| {
        view.update(cx, |v, _| {
            v.look.backdrop_fit = fit;
            v.launch_splash.as_mut().expect("splash").game = hero.clone();
        });
        wide_band_share(handle, cx)
    };
    let balanced = show(BackdropFit::Balanced, cx).expect("a band for balanced art");
    let whole = show(BackdropFit::Whole, cx).expect("a band for whole art");
    assert!(whole < balanced, "{whole} {balanced}");
    assert_eq!(show(BackdropFit::Fill, cx), None);
}
