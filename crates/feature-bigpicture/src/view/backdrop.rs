//! What fills the screen behind everything, as the theme says: the focused
//! game's art (blurred, tinted with the art's own colour, crossfading when
//! the focus moves on), a gradient, the user's picture, or the background
//! colour alone. Each is darkened toward the bottom and the left, where text
//! sits. The fade is a one-shot animation, so nothing is drawn while Big
//! Picture sits idle.
//!
//! Game art is held legible the way the library's backdrop is
//! ([`irori_ui::components::strongest_legible_weight`]): it shows as strongly
//! as the top bar's text still reads over its lightest and darkest tones,
//! never more than [`ART_OPACITY`]. Nothing here brightens, saturates or adds
//! contrast to the art: every layer is the art or the page colour laid over
//! it, and the tint ([`art_tint`]) is held to a middle lightness with no more
//! saturation than the art's.

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Hsla, IntoElement, ObjectFit,
    ParentElement as _, RenderImage, Styled as _, StyledImage as _, Window, div, linear_color_stop,
    linear_gradient, px,
};
use irori_core::GameInfo;
use irori_ui::components::{ArtImage, art_image_cover, art_img, strongest_legible_weight};
use irori_ui::motion::STANDARD;
use irori_ui::style::{art_tint, reduce_motion, visible_size};

use super::{BigPictureView, Colors, PageView, Tab};
use crate::layout::HomeLayout;
use crate::theme::Background;

/// Width in physical pixels of the stand-in shown until the blurred copy is
/// ready: stretched this far, linear filtering blurs it too.
const STAND_IN_WIDTH: u32 = 48;
/// The most the art shows, before the veil over everything.
const ART_OPACITY: f32 = 0.75;
/// The page colour laid over everything, art included.
const VEIL: f32 = 0.25;

/// Opacity of the art layer for art whose blurred copy runs from the first
/// to the second of `tones` (darkest, lightest; `None` for art not measured
/// yet, taken as black to white): the strongest, up to [`ART_OPACITY`], at
/// which `inks` still read on `bg` where only the veil shades the art (the
/// top bar). The veil keeps `1 - VEIL` of whatever lies under it.
fn art_opacity(bg: Hsla, inks: &[Hsla], tones: Option<[[u8; 3]; 2]>) -> f32 {
    let tones = tones.unwrap_or([[0; 3], [255; 3]]);
    strongest_legible_weight(bg, inks, tones, ART_OPACITY * (1. - VEIL)) / (1. - VEIL)
}

fn full_layer() -> Div {
    div().absolute().inset_0().size_full()
}

fn cover_img(img: gpui_kit::Img) -> gpui_kit::Img {
    img.absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

fn bg_grad(angle: f32, from: (f32, f32), to: (f32, f32), c: Colors) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        angle,
        linear_color_stop(c.background.opacity(from.0), from.1),
        linear_color_stop(c.background.opacity(to.0), to.1),
    ))
}

fn hero_size_px(window: &Window) -> (u32, u32) {
    let vis = visible_size(window);
    let scale = window.scale_factor();
    let w = (f32::from(vis.width) * scale).round().clamp(640.0, 3840.0) as u32;
    let h = (f32::from(vis.height) * scale).round().clamp(360.0, 2160.0) as u32;
    (w, h)
}

fn crossfade(el: Div, animate: bool, generation: u64) -> AnyElement {
    if animate {
        el.with_animation(
            ElementId::NamedInteger("bp-hero".into(), generation),
            Animation::new(STANDARD * 2).with_easing(gpui_kit::ease_in_out),
            |el, t| el.opacity(t),
        )
        .into_any_element()
    } else {
        el.into_any_element()
    }
}

/// One layer of art: the blurred backdrop of `game` (or its stand-in) on the
/// page colour, so a layer without art still covers the one below it.
fn layer(game: Option<&GameInfo>, c: Colors, cx: &mut App) -> Div {
    let url = game.and_then(|g| g.hero_art().map(str::to_owned));
    let ambient = url
        .as_deref()
        .and_then(|url| irori_ui::art::ambient(url, cx));
    let image = match &ambient {
        Some(a) => Some(gpui_kit::img(a.backdrop.clone())),
        None => url.and_then(|url| art_img(&url, STAND_IN_WIDTH, false, cx)),
    };
    let opacity = art_opacity(
        c.background,
        &[c.foreground, c.muted_foreground],
        ambient.as_ref().map(|a| [a.darkest, a.lightest]),
    );
    let tint = ambient.map(|a| art_tint(a.rgb, cx));
    full_layer()
        .bg(c.background)
        .when_some(image, |d, img| d.child(cover_img(img).opacity(opacity)))
        // The art's colour rising from the bottom, behind the covers.
        .when_some(tint, |d, tint| {
            d.child(div().absolute().inset_0().bg(linear_gradient(
                0.,
                linear_color_stop(tint.opacity(0.28), 0.),
                linear_color_stop(tint.opacity(0.), 0.7),
            )))
        })
}

/// Crisp full-bleed hero artwork with ambient fallback while full decode finishes.
fn crisp_art_layer(
    game: Option<&GameInfo>,
    (width_px, height_px): (u32, u32),
    image_cache: &gpui_kit::Entity<irori_ui::art::LruImageCache>,
    fallback_alpha: f32,
    paint_bg: bool,
    c: Colors,
    cx: &mut App,
) -> (Div, bool) {
    let url = game.and_then(|g| g.hero_art().map(str::to_owned));
    let state = match url.as_deref() {
        Some(u) => art_image_cover(u, width_px, height_px, false, cx),
        None => ArtImage::Missing,
    };
    let loading = matches!(state, ArtImage::Loading);
    let crisp = match state {
        ArtImage::Ready(img) => Some(img),
        ArtImage::Loading | ArtImage::Missing => None,
    };
    let fallback = crisp
        .is_none()
        .then(|| {
            url.as_deref()
                .and_then(|u| irori_ui::art::ambient_cached(u, cx))
                .map(|a| gpui_kit::img(a.backdrop))
        })
        .flatten();
    let layer = full_layer()
        .when(paint_bg || crisp.is_none(), |d| d.bg(c.background))
        .when_some(crisp, |d, img| {
            d.child(cover_img(img.image_cache(image_cache)))
        })
        .when_some(fallback, |d, img| {
            d.child(cover_img(img).opacity(fallback_alpha))
        });
    (layer, loading)
}

impl BigPictureView {
    fn sync_active_picture(
        &mut self,
        next: Option<&std::sync::Arc<gpui_kit::Image>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let same = match (&self.active_picture, next) {
            (Some(cur), Some(nxt)) => std::sync::Arc::ptr_eq(cur, nxt) || cur.id == nxt.id,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(old) = self.active_picture.take() {
            irori_ui::art::drop_image_asset(old, Some(window), cx);
        }
        self.active_picture = next.cloned();
    }

    /// Warm the on-disk hero cache for the immediate left/right neighbors on
    /// Home once focus has settled, so single-step browsing hits `Art::Ready`
    /// without prefetching passed-over games during rapid scrolling.
    fn prefetch_neighbor_heroes(&self, (width_px, height_px): (u32, u32), cx: &mut App) {
        if self.hero.as_ref().map(|g| g.id()) != self.focused_game().map(|g| g.id()) {
            return;
        }
        let Some((row, col)) = self.home_focused() else {
            return;
        };
        let games = self.home_games(row);
        for ix in [col.checked_sub(1), col.checked_add(1)]
            .into_iter()
            .flatten()
        {
            if let Some(url) = games.get(ix).and_then(|g| g.hero_art()) {
                irori_ui::art::prefetch_cover(url, width_px, height_px, false, cx);
            }
        }
    }

    fn render_preview_backdrop(
        &self,
        frame: Arc<RenderImage>,
        c: Colors,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let vis = visible_size(window);
        let video_aspect = super::ambient::frame_aspect(&frame);
        let right_w = super::ambient::backdrop_preview_width(
            f32::from(vis.width),
            f32::from(vis.height),
            video_aspect,
        );
        let media = match right_w {
            Some(w) => full_layer().bg(c.background).child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(w))
                    .overflow_hidden()
                    .child(cover_img(gpui_kit::img(frame)))
                    .child(bg_grad(90., (1.0, 0.0), (0.0, 0.34), c)),
            ),
            None => full_layer()
                .bg(c.background)
                .child(cover_img(gpui_kit::img(frame))),
        };
        if self.tab == Tab::Home {
            let wall = self.look.layout() == HomeLayout::Wall;
            return media
                .when(wall, |d| {
                    d.child(div().absolute().inset_0().bg(c.background.opacity(VEIL)))
                })
                .when(irori_ui::theme::reduce_transparency(cx), |d| {
                    d.child(div().absolute().inset_0().bg(c.background.opacity(0.45)))
                })
                .child(bg_grad(180., (0.78, 0.), (0., 0.24), c))
                .child(bg_grad(0., (0.95, 0.), (0., 0.44), c))
                .child(bg_grad(90., (0.84, 0.), (0., 0.56), c))
                .into_any_element();
        }
        media
            .child(div().absolute().inset_0().bg(c.background.opacity(VEIL)))
            .child(bg_grad(180., (0.55, 0.), (0., 0.22), c))
            .child(bg_grad(180., (0., 0.3), (0.92, 1.), c))
            .child(bg_grad(90., (0.85, 0.), (0., 0.6), c))
            .into_any_element()
    }

    pub(super) fn render_backdrop(
        &mut self,
        c: Colors,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let veiled = |d: Div| {
            // Legibility: a light veil overall, soft top edge vignette for the
            // transparent header, deep shade along the bottom and left.
            d.child(div().absolute().inset_0().bg(c.background.opacity(VEIL)))
                .child(bg_grad(180., (0.55, 0.), (0., 0.22), c))
                .child(bg_grad(180., (0., 0.3), (0.92, 1.), c))
                .child(bg_grad(90., (0.85, 0.), (0., 0.6), c))
        };
        let base = full_layer().bg(c.background);
        let theme_bg = self.look.theme().background.clone();
        match &theme_bg {
            Background::Picture(picture) => {
                self.sync_active_picture(Some(&picture.image), window, cx)
            }
            _ => self.sync_active_picture(None, window, cx),
        }
        match theme_bg {
            Background::Art => {}
            Background::Solid => return base.into_any_element(),
            Background::Gradient { from, to, angle } => {
                return veiled(base.child(div().absolute().inset_0().bg(linear_gradient(
                    angle as f32,
                    linear_color_stop(from.hsla(), 0.),
                    linear_color_stop(to.hsla(), 1.),
                ))))
                .into_any_element();
            }
            Background::Picture(picture) => {
                return veiled(base.child(cover_img(gpui_kit::img(picture.image))))
                    .into_any_element();
            }
        }
        if let Some(page) = self.page.as_ref() {
            let subview = page.view != PageView::Hero;
            let is_dark = c.background.l < 0.5;
            let (left_start, left_end) = match (subview, is_dark) {
                (true, true) => (0.88, 0.34),
                (true, false) => (0.90, 0.50),
                (false, true) => (0.90, 0.22),
                (false, false) => (0.92, 0.42),
            };
            let (bottom_start, bottom_end) = if subview { (0.30, 0.84) } else { (0.22, 0.96) };
            let page_game = self.page_game(cx);
            let target = page_game.as_deref().or(self.hero.as_deref());
            return crisp_art_layer(
                target,
                hero_size_px(window),
                &self.hero_image_cache,
                0.75,
                true,
                c,
                cx,
            )
            .0
            .child(bg_grad(90., (left_start, 0.), (left_end, 0.78), c))
            .child(bg_grad(180., (bottom_start, 0.), (bottom_end, 0.88), c))
            .into_any_element();
        }
        if let Some(game) = self.tab_game()
            && let Some(frame) = self.preview_frame_for(&game.id(), cx)
            && self.backdrop_handles_frame(&frame)
        {
            return self.render_preview_backdrop(frame, c, window, cx);
        }
        let animate = !reduce_motion(cx) && self.hero_gen > 0;
        let stack = |prev: Option<Div>, current: Div| {
            full_layer()
                .when_some(prev.filter(|_| animate), |d, p| d.child(p))
                .child(crossfade(current, animate, self.hero_gen))
        };
        if self.tab == Tab::Home {
            let size_px = hero_size_px(window);
            let prev = self.hero_prev.as_deref().map(|p| {
                crisp_art_layer(Some(p), size_px, &self.hero_image_cache, 0.8, true, c, cx).0
            });
            let (cur, cur_loading) = crisp_art_layer(
                self.hero.as_deref(),
                size_px,
                &self.hero_image_cache,
                0.8,
                prev.is_none(),
                c,
                cx,
            );
            self.prefetch_neighbor_heroes(size_px, cx);
            let layered = if cur_loading && let Some(prev) = prev {
                full_layer().child(prev)
            } else {
                stack(prev, cur)
            };
            return layered
                .when(irori_ui::theme::reduce_transparency(cx), |d| {
                    d.child(div().absolute().inset_0().bg(c.background.opacity(0.45)))
                })
                .child(bg_grad(180., (0.78, 0.), (0., 0.24), c))
                .child(bg_grad(0., (0.95, 0.), (0., 0.44), c))
                .child(bg_grad(90., (0.84, 0.), (0., 0.56), c))
                .into_any_element();
        }
        let prev = self.hero_prev.as_deref().map(|p| layer(Some(p), c, cx));
        veiled(stack(prev, layer(self.hero.as_deref(), c, cx))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Rgba;
    use irori_ui::style::{TEXT_CONTRAST, contrast};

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
            art_opacity(bg, &inks, None)
                <= art_opacity(bg, &inks, Some([[220; 3], [255; 3]])) + 1e-4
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
}
