//! Render a resolved game background, including its cached stand-in.
use crate::Colors;
use crate::backdrop_style::{
    BackdropArtInputs, BackdropArtSource, BackdropBlur, BackdropViewKind, ResolvedBackdropArt,
    resolve_backdrop_art, resolve_backdrop_source,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Hsla, ObjectFit, ParentElement as _, Styled as _, StyledImage as _, div,
    linear_color_stop, linear_gradient,
};
use irori_core::GameInfo;
use irori_ui::components::{ArtImage, art_image_cover, art_img};
use irori_ui::style::art_tint;
/// Width in physical pixels of the stand-in shown until the blurred copy is
/// ready: stretched this far, linear filtering blurs it too.
const STAND_IN_WIDTH: u32 = 48;

pub fn full_layer() -> Div {
    div().absolute().inset_0().size_full()
}

pub fn cover_img(img: gpui_kit::Img) -> gpui_kit::Img {
    img.absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

pub fn apply_veil(el: Div, veil: f32, bg: Hsla) -> Div {
    el.when(veil > 0.0, |d| {
        d.child(div().absolute().inset_0().bg(bg.opacity(veil)))
    })
}

/// Whether a backdrop art layer must paint `c.background` behind itself so any
/// previous crossfade layer beneath it cannot bleed through.
fn should_paint_layer_bg(paint_bg: bool, has_image: bool, image_opacity: f32) -> bool {
    paint_bg || !has_image || image_opacity < 1.0
}

/// Render a single game artwork backdrop layer (disk-cached ambient blur or
/// crisp full-bleed hero artwork) according to the resolved policy.
pub fn art_layer(
    game: Option<&GameInfo>,
    view: BackdropViewKind,
    style: (BackdropBlur, Option<u8>, bool, bool),
    size_px: (u32, u32),
    image_cache: &gpui_kit::Entity<irori_ui::art::LruImageCache>,
    c: Colors,
    cx: &mut App,
) -> (Div, bool, ResolvedBackdropArt) {
    let (user_blur, user_opacity, paint_bg, video_playing) = style;
    let url = game.and_then(|g| g.hero_art().map(str::to_owned));
    let reduce_transparency = irori_ui::theme::reduce_transparency(cx);
    let base = |d: Div, cx: &App| {
        if c.hearth && !reduce_transparency && user_opacity != Some(0) {
            d.bg(crate::hearth::light(c, game, cx))
        } else {
            d.bg(c.background)
        }
    };
    let inks = [c.foreground, c.muted_foreground];
    let resolve = |tones| {
        resolve_backdrop_art(&BackdropArtInputs {
            view,
            user_blur,
            user_opacity,
            pack_game_art: None,
            reduce_transparency,
            bg: c.background,
            inks: &inks,
            tones,
        })
    };
    if let BackdropArtSource::Ambient(blur) = resolve_backdrop_source(view, user_blur, None) {
        let ambient = url
            .as_deref()
            .and_then(|u| irori_ui::art::ambient_with_blur(u, blur, cx));
        let resolved = resolve(ambient.as_ref().map(|a| [a.darkest, a.lightest]));
        if resolved.image_opacity <= 0.0 {
            return (full_layer().bg(c.background), false, resolved);
        }
        let image = match &ambient {
            Some(a) => Some(gpui_kit::img(a.backdrop.clone())),
            None => url.and_then(|u| art_img(&u, STAND_IN_WIDTH, false, cx)),
        };
        let tint = (resolved.tint_opacity > 0.0)
            .then(|| ambient.map(|a| art_tint(a.rgb, cx)))
            .flatten();
        let div = full_layer()
            .when(
                should_paint_layer_bg(paint_bg, image.is_some(), resolved.image_opacity),
                |d| base(d, cx),
            )
            .when_some(image, |d, img| {
                d.child(cover_img(img).opacity(resolved.image_opacity))
            })
            .when_some(tint, |d, tint| {
                d.child(div().absolute().inset_0().bg(linear_gradient(
                    0.,
                    linear_color_stop(tint.opacity(resolved.tint_opacity), 0.),
                    linear_color_stop(tint.opacity(0.), 0.7),
                )))
            });
        return (div, false, resolved);
    }

    let cached_amb = url
        .as_deref()
        .and_then(|u| irori_ui::art::ambient_cached(u, cx));
    let resolved = resolve(cached_amb.as_ref().map(|a| [a.darkest, a.lightest]));
    if resolved.image_opacity <= 0.0 {
        return (full_layer().bg(c.background), false, resolved);
    }
    let state = url.as_deref().map_or(ArtImage::Missing, |u| {
        art_image_cover(u, size_px.0, size_px.1, false, cx)
    });
    let loading = matches!(state, ArtImage::Loading);
    let crisp = match state {
        ArtImage::Ready(img) => Some(img),
        ArtImage::Loading | ArtImage::Missing => None,
    };
    let animated = if crisp.is_some() && !video_playing {
        url.as_deref().and_then(|url| {
            crate::animated_art::bp_hero_animated_overlay(url, size_px, video_playing, 1.0, cx)
        })
    } else {
        None
    };
    let fallback = crisp
        .is_none()
        .then(|| cached_amb.map(|a| gpui_kit::img(a.backdrop)))
        .flatten();
    let layer = full_layer()
        .when(
            should_paint_layer_bg(paint_bg, crisp.is_some(), resolved.image_opacity),
            |d| base(d, cx),
        )
        .when_some(crisp, |d, img| {
            d.child(
                full_layer()
                    .opacity(resolved.image_opacity)
                    .child(cover_img(img.image_cache(image_cache)))
                    .children(animated),
            )
        })
        .when_some(fallback, |d, img| {
            d.child(cover_img(img).opacity(resolved.fallback_opacity))
        });
    (layer, loading, resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
