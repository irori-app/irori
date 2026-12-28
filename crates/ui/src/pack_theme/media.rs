//! Static pack media is decoded and reduced once on the loading worker.
//! The view owns a short-lived GPU lease. A/B candidates share the CPU buffer.
use super::{ActivePackState, LoadedDesktopPack};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    RenderImage, Rgba, Styled as _, StyledImage as _, Window, div, img,
};
use irori_core::settings::{LibraryBackground, UiPrefs};

use irori_packs::{WallpaperSpec, parse_hex_rgba, wallpaper};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Wallpaper {
    Solid(Option<[u8; 4]>),
    Texture {
        image: Arc<RenderImage>,
        tones: [[u8; 3]; 2],
        strength: f32,
        fit: Fit,
        gradient: bool,
    },
    Art {
        blur: Option<f32>,
        dim: Option<f32>,
    },
}

#[derive(Clone, Debug)]
pub struct PreparedPack {
    source: LoadedDesktopPack,
    pub media: Option<Wallpaper>,
    pub font: irori_packs::typeface::Request,
}

impl PreparedPack {
    pub fn palette(source: LoadedDesktopPack) -> Self {
        Self {
            source,
            media: None,
            font: Default::default(),
        }
    }
}

impl std::ops::Deref for PreparedPack {
    type Target = LoadedDesktopPack;
    fn deref(&self) -> &Self::Target {
        &self.source
    }
}

pub fn prepare(pack: LoadedDesktopPack, tv: bool) -> PreparedPack {
    let media = match Wallpaper::load(&pack, tv) {
        Ok(result) => result,
        Err(e) => {
            tracing::warn!(pack_id=%pack.manifest.id, "skipping wallpaper: {e}");
            Some(Wallpaper::Solid(None))
        }
    };
    let font = irori_packs::typeface::prepare(&pack.dir, &pack.manifest, &pack.discovered, tv)
        .unwrap_or_else(|e| {
            tracing::warn!(pack_id=%pack.manifest.id,"skipping typeface: {e}");
            irori_packs::typeface::Request::Missing
        });
    PreparedPack {
        font,
        source: pack,
        media,
    }
}

pub fn fit(value: Option<&str>) -> Fit {
    match value {
        Some("contain") => Fit::Contain,
        Some("fill" | "stretch") => Fit::Fill,
        _ => Fit::Cover,
    }
}

impl Wallpaper {
    fn load(pack: &LoadedDesktopPack, tv: bool) -> anyhow::Result<Option<Self>> {
        let spec = if tv {
            pack.manifest
                .bigpicture
                .as_ref()
                .and_then(|bp| bp.background.as_ref())
        } else {
            pack.manifest
                .desktop
                .as_ref()
                .and_then(|d| d.wallpaper.as_ref())
        };
        let (mut rgba, strength, fit, gradient) = match spec {
            None if !tv && pack.discovered.wallpaper.is_some() => {
                let Some(path) = pack
                    .discovered
                    .wallpaper
                    .as_deref()
                    .and_then(|p| p.to_str())
                else {
                    return Ok(None);
                };
                (
                    wallpaper::picture(&pack.dir, path, 16.)?,
                    1.,
                    Fit::Cover,
                    false,
                )
            }
            None => return Ok(None),
            Some(WallpaperSpec::Solid { color }) => {
                let color = color
                    .as_deref()
                    .map(parse_hex_rgba)
                    .transpose()?
                    .map(|(r, g, b, a)| [r, g, b, a]);
                return Ok(Some(Self::Solid(color)));
            }
            Some(WallpaperSpec::GameArt { blur_px, dim }) => {
                return Ok(Some(Self::Art {
                    blur: *blur_px,
                    dim: *dim,
                }));
            }
            Some(WallpaperSpec::Gradient { stops, angle }) => {
                (wallpaper::gradient(stops, *angle)?, 1., Fit::Fill, true)
            }
            Some(WallpaperSpec::Image {
                path,
                fit: mode,
                blur_px,
                opacity,
                dim,
            }) => {
                let weight =
                    opacity.unwrap_or(1.).clamp(0., 1.) * (1. - dim.unwrap_or(0.).clamp(0., 0.95));
                (
                    wallpaper::picture(&pack.dir, path, blur_px.unwrap_or(16.))?,
                    weight,
                    fit(mode.as_deref()),
                    false,
                )
            }
        };
        let tones = wallpaper::bounds(&rgba);
        for pixel in rgba.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]));
        Ok(Some(Self::Texture {
            image,
            tones,
            strength,
            fit,
            gradient,
        }))
    }

    /// No path access, no polling and no idle animation. Every frame draws at
    /// most one static image. Use the actual light/dark palette for contrast.
    pub fn layer(
        &self,
        bg: Hsla,
        inks: &[Hsla],
        max: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let base = div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(bg)
            .overflow_hidden();
        match self {
            Self::Art { .. } => None,
            Self::Solid(color) => {
                let mut d = base.debug_selector(|| "pack-wallpaper-solid".into());
                if let Some([r, g, b, a]) = *color {
                    let weight = super::strongest_legible_weight(
                        bg,
                        inks,
                        [[r, g, b]; 2],
                        max * a as f32 / 255.,
                    );
                    let color = Rgba {
                        r: r as f32 / 255.,
                        g: g as f32 / 255.,
                        b: b as f32 / 255.,
                        a: weight,
                    };
                    d = d.child(div().size_full().bg(Hsla::from(color)));
                }
                Some(d.into_any_element())
            }
            Self::Texture {
                image,
                tones,
                strength,
                fit,
                gradient,
            } => {
                let weight = super::strongest_legible_weight(bg, inks, *tones, *strength * max);
                let label = if *gradient {
                    "pack-wallpaper-gradient"
                } else {
                    "pack-wallpaper-image"
                };
                let mut d = base.debug_selector(move || label.into());
                if weight > 0. {
                    retain(image, window, cx);
                    d = d.child(
                        img(image.clone())
                            .absolute()
                            .inset_0()
                            .max_w_full()
                            .max_h_full()
                            .size_full()
                            .object_fit(fit.object_fit())
                            .opacity(weight),
                    );
                }
                Some(d.into_any_element())
            }
        }
    }
}

fn retain(image: &Arc<RenderImage>, window: &mut Window, cx: &mut App) {
    let id = image.id;
    window.use_keyed_state(("pack-wallpaper", id.0), cx, |_, cx| {
        cx.on_release(|image: &mut Arc<RenderImage>, cx| {
            let old = image.clone();
            cx.defer(move |cx| cx.drop_image(old, None));
        })
        .detach();
        image.clone()
    });
}

fn selected<'a>(prefs: &UiPrefs, cx: &'a App) -> Option<&'a PreparedPack> {
    let p = cx.try_global::<ActivePackState>()?.pack.as_ref()?;
    (p.is_dev || prefs.pack_slots.effective_desktop_pack() == Some(p.manifest.id.as_str()))
        .then_some(p)
}

pub fn wallpaper(prefs: &UiPrefs, cx: &App) -> Option<Wallpaper> {
    if !prefs.pack_layout.wallpaper
        || prefs.library_background != LibraryBackground::GameArt
        || prefs.library_background_strength == 0
        || crate::theme::reduce_transparency(cx)
    {
        return None;
    }
    selected(prefs, cx)?.media.clone()
}

pub fn supplied(prefs: &UiPrefs, cx: &App) -> (bool, bool) {
    let Some(p) = selected(prefs, cx) else {
        return (false, false);
    };
    (
        p.media.is_some(),
        p.manifest.desktop.as_ref().is_some_and(|d| {
            d.hero.is_some() || d.layout.as_ref().is_some_and(|l| l.hero_backdrop.is_some())
        }),
    )
}

pub fn blur_level(px: f32) -> crate::art::AmbientBlur {
    use crate::art::AmbientBlur;
    if px <= 0. {
        AmbientBlur::Sharp
    } else if px <= 16. {
        AmbientBlur::Standard
    } else {
        AmbientBlur::Soft
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Fill,
}
impl Fit {
    pub fn object_fit(self) -> ObjectFit {
        match self {
            Self::Cover => ObjectFit::Cover,
            Self::Contain => ObjectFit::Contain,
            Self::Fill => ObjectFit::Fill,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hero {
    pub hidden: bool,
    pub dim: f32,
    pub blur: Option<crate::art::AmbientBlur>,
    pub fit: Fit,
}

pub fn hero(prefs: &UiPrefs, cx: &App) -> Hero {
    if !prefs.pack_layout.hero {
        return Hero::default();
    }
    let Some(d) = selected(prefs, cx).and_then(|p| p.manifest.desktop.as_ref()) else {
        return Hero::default();
    };
    let hero = d.hero.as_ref();
    let mode = hero
        .and_then(|h| h.backdrop.as_deref())
        .or_else(|| d.layout.as_ref()?.hero_backdrop.as_deref());
    let blur = hero
        .and_then(|h| h.blur_px)
        .or_else(|| (mode == Some("blurred")).then_some(16.));
    Hero {
        hidden: matches!(mode, Some("none" | "solid" | "off")),
        dim: hero.and_then(|h| h.dim).unwrap_or(0.).clamp(0., 0.95),
        blur: blur.filter(|v| *v > 0.).map(blur_level),
        fit: fit(hero.and_then(|h| h.fit.as_deref())),
    }
}
