//! Big Picture animated game artwork policy, overlay helpers, and Appearance
//! editor labels/options.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Img, IntoElement as _, ObjectFit, ParentElement as _, Pixels, Rems,
    SharedString, Styled as _, StyledImage as _, div,
};
use irori_core::settings::AnimatedArtworkMode;
use irori_ui::animated_backdrop::animated_art_overlay;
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
    dim: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let opacity = if dim { 0.5 } else { 1.0 };
    animated_art_overlay(url, size_px, active, radius, ObjectFit::Cover, opacity, cx)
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
    pub icon: Option<Img>,
    pub title: &'a str,
    pub dims: (Rems, f32),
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
        icon,
        title,
        dims: (w_rem, ratio),
    } = input;
    match image {
        ArtImage::Ready(img) => {
            let anim = art_url.and_then(|u| {
                bp_tile_animated_overlay(u, px_size, active_anim, c.radius_lg, dim, cx)
            });
            div()
                .relative()
                .size_full()
                .child(
                    img.size_full()
                        .rounded(c.radius_lg)
                        .object_fit(ObjectFit::Cover)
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
        ArtImage::Missing => missing_tile(title, w_rem.0, w_rem.0 * ratio, c, cx),
    }
}

/// A title remains readable even in a short filmstrip or a small dock.
pub fn missing_tile(title: &str, width: f32, height: f32, c: Colors, cx: &App) -> AnyElement {
    let small = height < 6.5 || width < 5.5;
    let tiny = height < 3.0 || width < 3.0;
    let label = div()
        .w_full()
        .min_w_0()
        .font_bold()
        .text_color(c.foreground)
        .when(small, |d| d.text_sm().truncate())
        .when(!small, |d| {
            d.text_lg().line_clamp(if height < 10. { 2 } else { 4 })
        })
        .child(title.to_owned());
    v_flex()
        .size_full()
        .bg(missing_art_fill(cx))
        .when(small, |d| d.p_1().items_center().justify_center())
        .when(!small, |d| d.p_3().justify_between())
        .when(!small || tiny, |d| {
            d.child(Icon::new(IconName::Gamepad2).text_color(c.muted_foreground))
        })
        .when(!tiny, |d| d.child(label))
        .into_any_element()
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
