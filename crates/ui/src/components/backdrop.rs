//! A game's art filling a page behind its content: the copy blurred once on
//! disk by the art pipeline ([`crate::art::ambient`]), shown as strongly as
//! the theme's text allows over it and fading towards the page background
//! further down.
//!
//! Legibility is measured, not guessed: the art pipeline records the darkest
//! and lightest tones of the blurred copy, and the art is shown at the
//! strongest weight at which the theme's text and muted text still read at
//! WCAG AA over both, down to not at all. So everything drawn in the theme's
//! colours stays legible over it, and [`BackdropInk`] holds the colours of
//! panels over it to the same standard.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AbsoluteLength, App, Entity, Hsla, IntoElement, ObjectFit, ParentElement as _, RenderOnce,
    Rgba, SharedString, Styled, StyledImage as _, Window, div, img, linear_color_stop,
    linear_gradient,
};

use irori_core::GameInfo;
use irori_core::settings::{LibraryBackground, LibraryBackgroundBlur, UiPrefs};

use crate::art::{Ambient, AmbientBlur, LruImageCache, ambient, ambient_with_blur};
use crate::glass::over;
use crate::motion::fade_in;
use crate::style::{TEXT_CONTRAST, contrast, legible};

/// The most open-backdrop art shows at the top of the page, in dark and light themes.
const MAX_WEIGHT: [f32; 2] = [0.72, 0.42];
/// The most panel-backed art shows at the top of the page, in dark and light themes.
/// Light themes allow stronger art here while `strongest_legible_weight` still holds
/// foreground text to WCAG AA and `BackdropInk` lifts panel secondary text.
const PANEL_MAX_WEIGHT: [f32; 2] = [0.76, 0.62];
/// Step between the weights tried, from the most down to none.
const WEIGHT_STEP: f32 = 0.02;
/// How much of the top weight remains at the bottom of the page.
const BOTTOM_SHARE: f32 = 0.76;
/// Opacity of [`BackdropInk::panel`] in dark and light themes: enough body for
/// dense text while keeping subtle translucent depth over the recognizable art.
const PANEL_ALPHA: [f32; 2] = [0.60, 0.72];

/// Text colours for content drawn over an [`ArtBackdrop`] of the same art.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackdropInk {
    /// Body text and titles over the backdrop.
    pub text: Hsla,
    /// Secondary text over the backdrop.
    pub muted: Hsla,
    /// Fill of a panel over the backdrop (translucent).
    pub panel: Hsla,
    /// Secondary text on such a panel.
    pub panel_muted: Hsla,
    /// The darkest and the lightest the backdrop gets behind content, to hold
    /// other colours to with [`crate::style::legible`].
    pub surfaces: [Hsla; 2],
}

impl BackdropInk {
    /// The colours for content over the backdrop of `url` (`None`, or art
    /// not ready yet, is the plain page).
    pub fn of(url: Option<&str>, cx: &mut App) -> Self {
        let art = url.and_then(|u| ambient(u, cx));
        Self::for_ambient(art.as_ref(), false, cx)
    }

    /// Like [`Self::of`], paired with [`ArtBackdrop::panel_backed`] where dense
    /// body text sits inside translucent panels styled with [`Self::panel`] and
    /// [`Self::panel_muted`].
    pub fn of_panel_backed(url: Option<&str>, cx: &mut App) -> Self {
        let art = url.and_then(|u| ambient(u, cx));
        Self::for_ambient(art.as_ref(), true, cx)
    }

    /// Panel-backed ink matched to the library's active [`LibraryBackgroundBlur`]
    /// so sharp/soft library backdrops reuse the same cached ambient entry.
    pub fn of_library(prefs: &UiPrefs, url: Option<&str>, cx: &mut App) -> Self {
        let blur = ambient_blur_for(prefs.library_background_blur);
        let art = url.and_then(|u| ambient_with_blur(u, blur, cx));
        Self::for_ambient(art.as_ref(), true, cx)
    }

    fn for_ambient(art: Option<&Ambient>, panel_backed: bool, cx: &App) -> Self {
        let theme = cx.theme();
        let (bg, fg, muted) = (theme.background, theme.foreground, theme.muted_foreground);
        let panel_alpha = PANEL_ALPHA[usize::from(!theme.mode.is_dark())];
        let panel = bg.opacity(panel_alpha);
        let surfaces = match art {
            Some(a) => {
                let weight = weight_for(a, 1., panel_backed, cx);
                [a.darkest, a.lightest].map(|tone| over(srgb(tone).opacity(weight), bg))
            }
            None => [bg, bg],
        };
        let on_panel = surfaces.map(|s| over(panel, s));
        Self {
            text: legible(fg, &surfaces, TEXT_CONTRAST, cx),
            muted: legible(muted, &surfaces, TEXT_CONTRAST, cx),
            panel,
            panel_muted: legible(muted, &on_panel, TEXT_CONTRAST, cx),
            surfaces,
        }
    }
}

/// How strongly `art` shows at `strength` (0 to 1) in the current theme.
/// When `panel_backed` is true, secondary text sits inside translucent panels
/// (lifted to WCAG AA by [`BackdropInk`]), so only foreground contrast caps
/// open-backdrop weight.
fn weight_for(art: &Ambient, strength: f32, panel_backed: bool, cx: &App) -> f32 {
    let theme = cx.theme();
    let mode_ix = usize::from(!theme.mode.is_dark());
    let max = if panel_backed {
        PANEL_MAX_WEIGHT[mode_ix]
    } else {
        MAX_WEIGHT[mode_ix]
    };
    let tones = [art.darkest, art.lightest];
    if panel_backed {
        legible_weight_at(theme.background, &[theme.foreground], tones, max, strength)
    } else {
        legible_weight_at(
            theme.background,
            &[theme.foreground, theme.muted_foreground],
            tones,
            max,
            strength,
        )
    }
}

/// The legible weight of art up to `max`, capped at `strength` of `max`.
/// The search runs over the full range and strength only caps its answer:
/// searching from a scaled-down `max` steps through other weights and
/// could land a little above the full-strength answer.
fn legible_weight_at(bg: Hsla, inks: &[Hsla], tones: [[u8; 3]; 2], max: f32, strength: f32) -> f32 {
    strongest_legible_weight(bg, inks, tones, max).min(max * strength.clamp(0., 1.))
}

/// The opacity the art is drawn at: the legible weight at `strength`, then
/// `dim` of the way to none. Both only ever take weight away.
fn shown_weight(legible_at_strength: f32, dim: f32) -> f32 {
    legible_at_strength * (1. - dim.clamp(0., 1.))
}

/// The largest weight from `max` down to none at which every colour of
/// `inks` reads at [`TEXT_CONTRAST`] over both `tones` laid on `bg` at that
/// weight. Inks that don't read on `bg` alone get no art. Big Picture holds
/// its backdrop's art to it too.
pub fn strongest_legible_weight(bg: Hsla, inks: &[Hsla], tones: [[u8; 3]; 2], max: f32) -> f32 {
    let reads = |w: f32| {
        tones.iter().all(|tone| {
            let surface = over(srgb(*tone).opacity(w), bg);
            inks.iter()
                .all(|ink| contrast(*ink, surface) >= TEXT_CONTRAST)
        })
    };
    let steps = (max / WEIGHT_STEP).round() as u32;
    (0..steps)
        .map(|i| max - i as f32 * WEIGHT_STEP)
        .find(|w| reads(*w))
        .unwrap_or(0.)
}

fn srgb([r, g, b]: [u8; 3]) -> Hsla {
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    }
    .into()
}

/// The art the library shows behind its covers, as `prefs` ask: `game`'s (the
/// focused, else last played, else first shown) or the user's picture, as an
/// art-store URL.
/// None for no background, and while the system asks windows not to be
/// see-through, which a picture behind text is as much as glass.
pub fn library_backdrop_url(prefs: &UiPrefs, game: Option<&GameInfo>, cx: &App) -> Option<String> {
    if crate::theme::reduce_transparency(cx) || prefs.library_background_strength == 0 {
        return None;
    }
    match prefs.library_background {
        LibraryBackground::None => None,
        LibraryBackground::GameArt => game?.hero_art().map(str::to_owned),
        LibraryBackground::Picture => {
            let picture = prefs.library_background_picture.trim();
            (!picture.is_empty()).then(|| format!("file://{picture}"))
        }
    }
}

/// Map the user's [`LibraryBackgroundBlur`] preference to an [`AmbientBlur`].
pub fn ambient_blur_for(pref: LibraryBackgroundBlur) -> AmbientBlur {
    match pref {
        LibraryBackgroundBlur::Soft => AmbientBlur::Soft,
        LibraryBackgroundBlur::Standard => AmbientBlur::Standard,
        LibraryBackgroundBlur::Sharp => AmbientBlur::Sharp,
    }
}

/// The library's [`ArtBackdrop`] of `url`, at the blur, strength, and dim in
/// `prefs`. Uses panel-backed legibility weight so game art stays crisp and
/// recognizable while callers pair it with [`BackdropInk::of_library`] for
/// legible secondary text.
pub fn library_backdrop(prefs: &UiPrefs, url: Option<String>) -> ArtBackdrop {
    ArtBackdrop::new(url)
        .panel_backed()
        .blur(ambient_blur_for(prefs.library_background_blur))
        .strength(prefs.library_background_strength.min(100) as f32 / 100.)
        .dim(prefs.library_background_dim.min(100) as f32 / 100.)
}

/// A game's blurred art filling its parent (which should be `relative`),
/// over the theme's background. Place it first, so content paints over it,
/// and colour that content with [`BackdropInk::of`] for the same art.
///
/// Costs nothing per frame beyond drawing one small image: the blur is made
/// once and kept on disk. Until it exists the page shows its plain background.
#[derive(IntoElement)]
pub struct ArtBackdrop {
    url: Option<SharedString>,
    previous_url: Option<SharedString>,
    cache: Option<Entity<LruImageCache>>,
    strength: f32,
    dim: f32,
    panel_backed: bool,
    blur: AmbientBlur,
    radius: Option<AbsoluteLength>,
    radius_right: Option<AbsoluteLength>,
    no_fade: bool,
}

impl ArtBackdrop {
    /// The backdrop of `url`, typically the game's hero art.
    pub fn new(url: Option<impl Into<SharedString>>) -> Self {
        Self {
            url: url.map(Into::into),
            previous_url: None,
            cache: None,
            strength: 1.,
            dim: 0.,
            panel_backed: false,
            blur: AmbientBlur::Standard,
            radius: None,
            radius_right: None,
            no_fade: false,
        }
    }

    /// Previous backdrop URL to hold underneath while `url` fades in, so
    /// switching games crossfades art-to-art instead of dipping through `bg`.
    pub fn previous(mut self, url: Option<impl Into<SharedString>>) -> Self {
        self.previous_url = url.map(Into::into);
        self
    }

    /// Skip the internal `fade_in` animation when a parent container already
    /// crossfades this surface (such as the library drawer).
    pub fn no_fade(mut self) -> Self {
        self.no_fade = true;
        self
    }

    /// Clip the backdrop's layers to `radius` on all four corners so it never
    /// bleeds square corners past a rounded card or dialog frame.
    pub fn radius(mut self, radius: impl Into<AbsoluteLength>) -> Self {
        self.radius = Some(radius.into());
        self.radius_right = None;
        self
    }

    /// Clip the backdrop's layers to `radius` on the right corners only
    /// (for right-side preview panes inside a rounded dialog).
    pub fn radius_right(mut self, radius: impl Into<AbsoluteLength>) -> Self {
        self.radius_right = Some(radius.into());
        self.radius = None;
        self
    }

    /// Use the softer blur radius (`4.0` sigma) suited to dense forms such as Game Settings.
    pub fn soft_blur(mut self) -> Self {
        self.blur = AmbientBlur::Soft;
        self
    }

    /// Select the ambient blur preset (`Soft`, `Standard`, or `Sharp`).
    pub fn blur(mut self, blur: AmbientBlur) -> Self {
        self.blur = blur;
        self
    }

    /// Use panel-backed weight calculation (pair with [`BackdropInk::of_panel_backed`]).
    pub fn panel_backed(mut self) -> Self {
        self.panel_backed = true;
        self
    }

    /// Show the art at `strength` (0 to 1) of the most the theme's text
    /// stays legible over. Weaker art only reads better, so this never
    /// costs legibility.
    pub fn strength(mut self, strength: f32) -> Self {
        self.strength = strength.clamp(0., 1.);
        self
    }

    /// Lay the theme's background over the art at `dim` (0 to 1).
    pub fn dim(mut self, dim: f32) -> Self {
        self.dim = dim.clamp(0., 1.);
        self
    }

    /// Keep the decoded image in `cache` rather than the window's own.
    pub fn image_cache(mut self, cache: &Entity<LruImageCache>) -> Self {
        self.cache = Some(cache.clone());
        self
    }
}

impl RenderOnce for ArtBackdrop {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let art = self
            .url
            .as_deref()
            .and_then(|u| ambient_with_blur(u, self.blur, cx));
        let prev_art = self
            .previous_url
            .as_deref()
            .and_then(|u| ambient_with_blur(u, self.blur, cx));
        let bg = cx.theme().background;
        let radius = self.radius;
        let radius_right = self.radius_right;
        let radius_tl = (radius.is_none() && radius_right.is_none())
            .then(|| crate::surface::content_top_left_radius(cx))
            .flatten();
        let base = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .when_some(radius, |el, r| el.rounded(r))
            .when_some(radius_right, |el, r| el.rounded_r(r))
            .when_some(radius_tl, |el, r| el.rounded_tl(r))
            .bg(bg);
        let cache = crate::surface::backdrop_cache(cx).or(self.cache);
        let build_layer = |ambient: &Ambient, weight: f32, opaque_bg: bool| {
            let image = img(ambient.backdrop.clone())
                .absolute()
                .inset_0()
                .size_full()
                .when_some(radius, |el, r| el.rounded(r))
                .when_some(radius_right, |el, r| el.rounded_r(r))
                .when_some(radius_tl, |el, r| el.rounded_tl(r))
                .object_fit(ObjectFit::Cover)
                .opacity(weight)
                .when_some(cache.clone(), |i, cache| i.image_cache(&cache));
            // Fade the art out down the page, so long content ends on the theme's
            // own background rather than on the bottom of the picture.
            let scrim = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when_some(radius, |el, r| el.rounded(r))
                .when_some(radius_right, |el, r| el.rounded_r(r))
                .when_some(radius_tl, |el, r| el.rounded_tl(r))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(bg.opacity(0.), 0.2),
                    linear_color_stop(bg.opacity(1. - BOTTOM_SHARE), 1.),
                ));
            div()
                .absolute()
                .inset_0()
                .size_full()
                .when(opaque_bg, |d| {
                    d.when_some(radius, |el, r| el.rounded(r))
                        .when_some(radius_right, |el, r| el.rounded_r(r))
                        .when_some(radius_tl, |el, r| el.rounded_tl(r))
                        .bg(bg)
                })
                .child(image)
                .child(scrim)
        };
        let prev_layer = prev_art.as_ref().and_then(|prev| {
            let w = shown_weight(
                weight_for(prev, self.strength, self.panel_backed, cx),
                self.dim,
            );
            (w > 0.).then_some((prev, w))
        });
        let Some(art) = art else {
            if let Some((prev, w)) = prev_layer {
                crate::surface::set_backdrop_path(Some(prev.backdrop.clone()), cx);
                return base.child(build_layer(prev, w, false));
            }
            crate::surface::set_backdrop_path(None, cx);
            return base;
        };
        let weight = shown_weight(
            weight_for(&art, self.strength, self.panel_backed, cx),
            self.dim,
        );
        if weight <= 0. {
            crate::surface::set_backdrop_path(None, cx);
            return base;
        }
        let panel = crate::surface::panel_blur(cx)
            .map(crate::pack_theme::media::blur_level)
            .filter(|preset| *preset != self.blur)
            .and_then(|blur| ambient_with_blur(self.url.as_deref()?, blur, cx));
        crate::surface::set_backdrop_path(
            Some(panel.as_ref().unwrap_or(&art).backdrop.clone()),
            cx,
        );
        let skip_fade = self.no_fade || crate::style::reduce_motion(cx);
        let prev_underlay = (!skip_fade)
            .then(|| {
                prev_layer
                    .filter(|(prev, _)| prev.backdrop != art.backdrop)
                    .map(|(prev, w)| build_layer(prev, w, false))
            })
            .flatten();
        let has_underlay = prev_underlay.is_some();
        let layers = build_layer(&art, weight, has_underlay);
        let key = SharedString::from(format!("art-backdrop-{}", art.backdrop.display()));
        base.children(prev_underlay).child(if skip_fade {
            layers.into_any_element()
        } else {
            fade_in(key, layers)
        })
    }
}

#[cfg(test)]
#[path = "backdrop_tests.rs"]
mod tests;
