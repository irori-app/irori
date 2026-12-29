//! What fills the screen behind everything, as the theme says: the focused
//! game's art (blurred, tinted with the art's own colour, crossfading when
//! the focus moves on), a gradient, the user's picture, or the background
//! colour alone. Each is darkened toward the bottom and the left, where text
//! sits. The fade is a one-shot animation, so nothing is drawn while Big
//! Picture sits idle.
//!
//! Library art is held legible the way the desktop backdrop is
//! ([`irori_ui::components::strongest_legible_weight`]): it shows as strongly
//! as the top bar's text still reads over its lightest and darkest tones,
//! capped at the selected opacity. Nothing here brightens, saturates or adds
//! contrast to the art: every layer is the art or the page colour laid over
//! it, and the tint ([`art_tint`]) is held to a middle lightness with no more
//! saturation than the art's.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Hsla, IntoElement, ObjectFit,
    ParentElement as _, RenderImage, Styled as _, StyledImage as _, Window, div, linear_color_stop,
    linear_gradient, px,
};
use irori_core::GameInfo;
use irori_ui::components::{ArtImage, art_image_cover, art_img};
use irori_ui::motion::STANDARD;
use irori_ui::style::{art_tint, reduce_motion, visible_size};
use irori_ui_bigpicture::backdrop_style::{
    BackdropArtInputs, BackdropArtSource, BackdropBlur, BackdropViewKind, ResolvedBackdropArt,
    VEIL, resolve_backdrop_art, resolve_backdrop_source,
};

use super::{BigPictureView, Colors, PageView, Tab};
use crate::layout::HomeLayout;
use crate::theme::Background;

/// Width in physical pixels of the stand-in shown until the blurred copy is
/// ready: stretched this far, linear filtering blurs it too.
const STAND_IN_WIDTH: u32 = 48;

fn full_layer() -> Div {
    div().absolute().inset_0().size_full()
}

fn cover_img(img: gpui_kit::Img) -> gpui_kit::Img {
    img.absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

fn fade_in_preview(el: Div, reveal_gen: u64, cx: &App) -> AnyElement {
    if reduce_motion(cx) {
        return el.into_any_element();
    }
    el.with_animation(
        ElementId::Name(format!("bp-preview-fade-{reveal_gen}").into()),
        Animation::new(STANDARD).with_easing(gpui_kit::ease_in_out),
        |el, t| el.opacity(t),
    )
    .into_any_element()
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

pub(super) struct HeroBlend {
    outgoing: Arc<GameInfo>,
    started: Option<Instant>,
}

impl HeroBlend {
    // Image readiness, not the focus change, starts the clock. The image cache
    // wakes us when loading completes, so there is no polling while we wait.
    fn opacity(&mut self, loading: bool, now: Instant) -> f32 {
        if loading {
            self.started = None;
            return 0.0;
        }
        let start = *self.started.get_or_insert(now);
        let t = now.saturating_duration_since(start).as_secs_f32() / STANDARD.as_secs_f32();
        gpui_kit::ease_in_out(t.min(1.0))
    }
}

fn apply_veil(el: Div, veil: f32, bg: Hsla) -> Div {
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
fn art_layer(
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
                |d| d.bg(c.background),
            )
            .when_some(image, |d, img| {
                d.child(cover_img(img.image_cache(image_cache)).opacity(resolved.image_opacity))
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
            irori_ui_bigpicture::animated_art::bp_hero_animated_overlay(
                url,
                size_px,
                video_playing,
                1.0,
                cx,
            )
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
            |d| d.bg(c.background),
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

impl BigPictureView {
    pub(super) fn replace_hero(&mut self, next: Option<Arc<GameInfo>>) {
        if next.is_none() {
            self.hero = None;
            self.hero_blend = None;
            return;
        }
        // A -> loading B -> C must blend from A, never from a blank B.
        let previous = self
            .hero_blend
            .take()
            .filter(|b| b.started.is_none())
            .map(|b| b.outgoing)
            .or_else(|| self.hero.take());
        self.hero_blend = previous
            .filter(|old| {
                old.hero_art().is_some()
                    && old.hero_art() != next.as_deref().and_then(GameInfo::hero_art)
            })
            .map(|outgoing| HeroBlend {
                outgoing,
                started: None,
            });
        self.hero = next;
    }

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

    fn preview_media_layer(frame: Arc<RenderImage>, c: Colors, window: &Window) -> Div {
        let vis = visible_size(window);
        let video_aspect = super::ambient::frame_aspect(&frame);
        let right_w = super::ambient::backdrop_preview_width(
            f32::from(vis.width),
            f32::from(vis.height),
            video_aspect,
        );
        match right_w {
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
        }
    }

    fn render_preview_backdrop(
        &self,
        frame: Arc<RenderImage>,
        reveal_gen: u64,
        c: Colors,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let media = Self::preview_media_layer(frame, c, window);
        let layer = if self.tab == Tab::Home {
            let wall = matches!(self.look.layout(), HomeLayout::Wall | HomeLayout::Tiles);
            media
                .when(wall, |d| {
                    d.child(div().absolute().inset_0().bg(c.background.opacity(VEIL)))
                })
                .when(irori_ui::theme::reduce_transparency(cx), |d| {
                    d.child(div().absolute().inset_0().bg(c.background.opacity(0.45)))
                })
                .child(bg_grad(180., (0.78, 0.), (0., 0.24), c))
                .child(bg_grad(0., (0.95, 0.), (0., 0.44), c))
                .child(bg_grad(90., (0.84, 0.), (0., 0.56), c))
        } else {
            media
                .child(div().absolute().inset_0().bg(c.background.opacity(VEIL)))
                .child(bg_grad(180., (0.55, 0.), (0., 0.22), c))
                .child(bg_grad(180., (0., 0.3), (0.92, 1.), c))
                .child(bg_grad(90., (0.85, 0.), (0., 0.6), c))
        };
        fade_in_preview(layer, reveal_gen, cx)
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
        if !matches!(theme_bg, Background::Art)
            || self.page.is_some()
            || cx.reduce_motion()
            || reduce_motion(cx)
        {
            self.hero_blend = None;
        }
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
        let user_blur = self.look.backdrop_blur();
        let user_opacity = self.look.backdrop_opacity();
        let size_px = hero_size_px(window);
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
            let page_video = (!subview)
                .then(|| {
                    let g = page_game.as_ref()?;
                    let id = g.id();
                    let frame = self.preview_frame_for(&id, cx)?;
                    self.backdrop_handles_frame(&frame).then(|| {
                        let reveal_gen = self.preview_reveal_gen(&id, cx).unwrap_or(0);
                        fade_in_preview(Self::preview_media_layer(frame, c, window), reveal_gen, cx)
                    })
                })
                .flatten();
            let (base_art, _, resolved) = art_layer(
                target,
                BackdropViewKind::GameDetails { subview },
                (user_blur, user_opacity, true, page_video.is_some()),
                size_px,
                &self.hero_image_cache,
                c,
                cx,
            );
            return apply_veil(base_art, resolved.veil_opacity, c.background)
                .when_some(page_video, |d, el| d.child(el))
                .child(bg_grad(90., (left_start, 0.), (left_end, 0.78), c))
                .child(bg_grad(180., (bottom_start, 0.), (bottom_end, 0.88), c))
                .into_any_element();
        }
        if self.tab == Tab::Home && matches!(self.overlay, Some(super::Overlay::Menu { .. })) {
            let (art, _, resolved) = art_layer(
                self.tab_game().map(Arc::as_ref),
                BackdropViewKind::Home,
                (user_blur, user_opacity, true, false),
                size_px,
                &self.hero_image_cache,
                c,
                cx,
            );
            return apply_veil(art, resolved.veil_opacity, c.background)
                .child(bg_grad(180., (0.08, 0.15), (0.9, 0.86), c))
                .child(bg_grad(90., (0.9, 0.15), (0., 0.68), c))
                .into_any_element();
        }
        let preview_overlay = self.tab_game().and_then(|game| {
            let id = game.id();
            let frame = self.preview_frame_for(&id, cx)?;
            self.backdrop_handles_frame(&frame).then(|| {
                let reveal_gen = self.preview_reveal_gen(&id, cx).unwrap_or(0);
                self.render_preview_backdrop(frame, reveal_gen, c, window, cx)
            })
        });
        let is_home = self.tab == Tab::Home;
        let view = if is_home {
            BackdropViewKind::Home
        } else {
            BackdropViewKind::Library
        };
        let (cur, cur_loading, resolved) = art_layer(
            self.hero.as_deref(),
            view,
            (
                user_blur,
                user_opacity,
                self.hero_blend.is_none() || !is_home,
                preview_overlay.is_some(),
            ),
            size_px,
            &self.hero_image_cache,
            c,
            cx,
        );
        if is_home
            && resolved.source == BackdropArtSource::Crisp
            && resolved.image_opacity > 0.0
            && window.is_window_active()
            && self.launch_splash.is_none()
            && !irori_ui::backend(cx).activity.busy()
        {
            self.prefetch_neighbor_heroes(size_px, cx);
        }
        let opacity = self.hero_blend.as_mut().map_or(1.0, |blend| {
            blend.opacity(cur_loading, cx.background_executor().now())
        });
        let layered = if opacity < 1.0
            && let Some(blend) = &self.hero_blend
        {
            let (prev, _, _) = art_layer(
                Some(&blend.outgoing),
                view,
                (user_blur, user_opacity, true, true),
                size_px,
                &self.hero_image_cache,
                c,
                cx,
            );
            if cur_loading {
                full_layer().child(prev)
            } else {
                window.request_animation_frame();
                full_layer().child(prev).child(cur.opacity(opacity))
            }
        } else {
            self.hero_blend = None;
            full_layer().child(cur)
        };
        let still = apply_veil(layered, resolved.veil_opacity, c.background);
        let still = if is_home {
            still
                .child(bg_grad(180., (0.78, 0.), (0., 0.24), c))
                .child(bg_grad(0., (0.95, 0.), (0., 0.44), c))
                .child(bg_grad(90., (0.84, 0.), (0., 0.56), c))
        } else {
            still
                .child(bg_grad(180., (0.55, 0.), (0., 0.22), c))
                .child(bg_grad(180., (0., 0.3), (0.92, 1.), c))
                .child(bg_grad(90., (0.85, 0.), (0., 0.6), c))
        };
        full_layer()
            .child(still)
            .when_some(preview_overlay, |d, el| d.child(el))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "backdrop_tests.rs"]
mod tests;
