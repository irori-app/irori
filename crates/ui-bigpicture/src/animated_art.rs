//! Big Picture animated game artwork policy, overlay helpers, and Appearance
//! editor labels/options.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, Img, IntoElement as _, ObjectFit, ParentElement as _, Pixels, Rems,
    SharedString, Styled as _, StyledImage as _, div, img,
};
use irori_core::settings::AnimatedArtworkMode;
use irori_ui::animated_backdrop::animated_art_overlay;
use irori_ui::art::AmbientBlur;
use irori_ui::components::{ArtImage, art_loading, missing_art_fill, program_icon_cover};
use irori_ui::i18n::t;

use crate::Colors;
use crate::hooks::PickerOption;

/// Localized display label for an [`AnimatedArtworkMode`] option.
pub fn animated_artwork_label(mode: AnimatedArtworkMode) -> SharedString {
    t(match mode {
        AnimatedArtworkMode::Off => "bigpicture.editor.animated_art_off",
        AnimatedArtworkMode::HoverOrSelection => "bigpicture.editor.animated_art_hover",
        AnimatedArtworkMode::Always => "bigpicture.editor.animated_art_always",
    })
}

/// Picker options for [`crate::EditorRow::AnimatedArtwork`].
pub fn animated_artwork_options(current: AnimatedArtworkMode) -> Vec<PickerOption> {
    AnimatedArtworkMode::ALL
        .into_iter()
        .map(|mode| PickerOption {
            label: animated_artwork_label(mode),
            subtitle: None,
            badge: None,
            dot: None,
            selected: mode == current,
            locked: false,
        })
        .collect()
}

/// Map a picker index back to an [`AnimatedArtworkMode`].
pub fn mode_at_index(ix: usize) -> Option<AnimatedArtworkMode> {
    AnimatedArtworkMode::ALL.get(ix).copied()
}

/// Overlay a streaming animated frame on a Big Picture cover tile when enabled.
pub fn bp_tile_animated_overlay(
    url: &str,
    size_px: (u32, u32),
    active: bool,
    radius: Pixels,
    fit: ObjectFit,
    dim: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let opacity = if dim { 0.5 } else { 1.0 };
    animated_art_overlay(url, size_px, active, radius, fit, opacity, cx)
}

/// Overlay a streaming animated frame on Big Picture's hero backdrop, pausing
/// automatically whenever a video preview is active so video and animated hero
/// artwork never decode concurrently.
pub fn bp_hero_animated_overlay(
    url: &str,
    size_px: (u32, u32),
    video_playing: bool,
    opacity: f32,
    cx: &mut App,
) -> Option<AnyElement> {
    if video_playing {
        return None;
    }
    animated_art_overlay(
        url,
        size_px,
        true,
        Pixels::ZERO,
        ObjectFit::Cover,
        opacity,
        cx,
    )
}

/// Inputs for rendering a Big Picture cover tile's base + animated artwork layer.
pub struct BpTileArt<'a> {
    pub image: ArtImage,
    pub art_url: Option<&'a str>,
    pub px_size: (u32, u32),
    pub active_anim: bool,
    pub dim: bool,
    pub contain: bool,
    pub ambient_bg: Option<Hsla>,
    pub icon: Option<Img>,
    pub game: &'a irori_core::GameInfo,
    pub dims: (Rems, f32),
    /// Draw the art whole over a blurred copy instead of cropping it.
    pub whole: bool,
}

/// What fills the room around art drawn whole: a blurred, dimmed copy of
/// `url`, faded like the art when `dim`. `None` until the copy is ready.
pub fn whole_art_fill(
    url: &str,
    radius: Pixels,
    dim: bool,
    c: Colors,
    cx: &mut App,
) -> Option<AnyElement> {
    let ambient = irori_ui::art::ambient_with_blur(url, AmbientBlur::Soft, cx)?;
    let copy = img(ambient.backdrop)
        .size_full()
        .rounded(radius)
        .object_fit(ObjectFit::Cover);
    let scrim = div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .bg(c.background.opacity(0.4));
    Some(
        div()
            .absolute()
            .inset_0()
            .when(dim, |d| d.opacity(0.5))
            .child(copy)
            .child(scrim)
            .into_any_element(),
    )
}

/// Render a Big Picture cover tile's art layer (static thumbnail + optional
/// single-frame animated overlay, loading skeleton, program icon, or fallback).
pub fn render_bp_tile_art(input: BpTileArt<'_>, c: Colors, cx: &mut App) -> AnyElement {
    let BpTileArt {
        image,
        art_url,
        px_size,
        active_anim,
        dim,
        contain,
        ambient_bg,
        icon,
        game,
        dims: (w_rem, ratio),
        whole,
    } = input;
    let title = game.title.as_str();
    match image {
        ArtImage::Ready(img) => {
            // The corners belong to the fill when the art is drawn whole.
            let radius = if whole { Pixels::ZERO } else { c.radius_lg };
            let fit = || {
                if whole || contain {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                }
            };
            let anim = art_url.and_then(|u| {
                bp_tile_animated_overlay(u, px_size, active_anim, radius, fit(), dim, cx)
            });
            let fill = art_url
                .filter(|_| whole)
                .and_then(|u| whole_art_fill(u, c.radius_lg, dim, c, cx));
            div()
                .relative()
                .size_full()
                .children(fill)
                .when(contain && !whole, |d| {
                    d.when_some(ambient_bg, |d, bg| d.bg(bg)).p_1()
                })
                .child(
                    img.relative()
                        .size_full()
                        .rounded(radius)
                        .object_fit(fit())
                        .when(dim, |img| img.opacity(0.5)),
                )
                .children(anim)
                .into_any_element()
        }
        ArtImage::Loading => art_loading(),
        ArtImage::Missing if let Some(icon) = icon => program_icon_cover(
            icon,
            &title.to_owned().into(),
            w_rem,
            ratio,
            c.foreground,
            cx,
        ),
        ArtImage::Missing if c.hearth && w_rem.0 >= 5.0 && w_rem.0 * ratio >= 4.5 => {
            let badge = irori_ui::components::runner_icon(game.runner_ref(), IconName::Gamepad2)
                .text_color(c.foreground.opacity(0.85));
            crate::hearth::edition(c, &game.title)
                .render(title, badge, w_rem.0, w_rem.0 * ratio)
                .into_any_element()
        }
        ArtImage::Missing => v_flex()
            .size_full()
            .justify_between()
            .p_3()
            .bg(missing_art_fill(cx))
            .child(Icon::new(IconName::Gamepad2).text_color(c.muted_foreground))
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .line_clamp(4)
                    .text_color(c.foreground)
                    .child(title.to_owned()),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_index_and_options_round_trip() {
        for (ix, mode) in AnimatedArtworkMode::ALL.into_iter().enumerate() {
            assert_eq!(mode_at_index(ix), Some(mode));
            let opts = animated_artwork_options(mode);
            assert_eq!(opts.len(), 3);
            assert!(opts[ix].selected);
            assert_eq!(opts.iter().filter(|o| o.selected).count(), 1);
        }
        assert_eq!(mode_at_index(99), None);
    }
}
