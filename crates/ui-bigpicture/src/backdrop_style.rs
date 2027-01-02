//! Pure blur and opacity compositing policy for Big Picture game artwork
//! backdrops across Home, Library, and Game Details.
//!
//! Composes cleanly with declarative pack v2 `WallpaperSpec::GameArt` defaults,
//! explicit `BigPicturePrefs` settings, `BpUserOverrides`, WCAG 2.1 top-bar
//! legibility clamping (`strongest_legible_weight`), and `reduce_transparency`
//! accessibility floors. Reuses existing disk-cached `AmbientBlur::Standard`
//! (sigma 1.1) and `AmbientBlur::Soft` (sigma 4.0) with zero extra idle CPU or
//! GPU cost.

use gpui_kit::{Hsla, SharedString};
use irori_packs::manifest::WallpaperSpec;
use irori_ui::art::AmbientBlur;
use irori_ui::components::strongest_legible_weight;
use irori_ui::i18n::t;

use crate::hooks::PickerOption;

/// Default maximum artwork visibility in Library before the veil.
pub const ART_OPACITY: f32 = 0.75;
/// Default page-colour veil over Library's backdrop.
pub const VEIL: f32 = 0.25;
/// Minimum full-screen veil applied when `reduce_transparency` is enabled.
pub const REDUCE_TRANSPARENCY_VEIL: f32 = 0.45;
/// Default bottom tint gradient peak opacity for blurred ambient artwork.
pub const AMBIENT_TINT_OPACITY: f32 = 0.28;

/// Discrete opacity quick presets offered in the 10-foot Appearance drawer.
pub const BACKDROP_OPACITY_PRESETS: [Option<u8>; 6] =
    [None, Some(0), Some(25), Some(50), Some(75), Some(100)];

/// User-facing blur mode for Big Picture game artwork backdrops.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BackdropBlur {
    /// Preserve each view's built-in default (or active pack default):
    /// crisp hero art on Home & Game Details, subtle ambient blur on Library.
    #[default]
    Auto,
    /// Always render crisp full-bleed artwork with zero blur.
    Off,
    /// Disk-cached light ambient blur (`AmbientBlur::Standard`, sigma 1.1).
    Standard,
    /// Disk-cached deep ambient blur (`AmbientBlur::Soft`, sigma 4.0).
    Soft,
}

impl BackdropBlur {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Off, Self::Standard, Self::Soft];

    /// Parse a persisted or pack-supplied blur identifier.
    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Self::Auto),
            "off" | "none" => Some(Self::Off),
            "standard" | "subtle" => Some(Self::Standard),
            "soft" | "heavy" => Some(Self::Soft),
            _ => None,
        }
    }

    /// Parse an optional `BigPicturePrefs::backdrop_blur` string, falling back
    /// to [`Self::Auto`] on `None` or unknown future values.
    pub fn from_pref(raw: Option<&str>) -> Self {
        raw.and_then(Self::from_id).unwrap_or(Self::Auto)
    }

    /// Map a declarative pack's `WallpaperSpec::GameArt { blur_px, .. }` value
    /// to the closest disk-cached blur tier.
    pub fn from_pack_blur_px(blur_px: f32) -> Self {
        if !blur_px.is_finite() {
            return Self::Auto;
        }
        let clamped = blur_px.clamp(0.0, 64.0);
        if clamped <= 0.5 {
            Self::Off
        } else if clamped <= 16.0 {
            Self::Standard
        } else {
            Self::Soft
        }
    }

    /// Canonical string identifier for serialization and testing.
    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Standard => "standard",
            Self::Soft => "soft",
        }
    }

    /// Value stored in `BigPicturePrefs::backdrop_blur` (`None` for Auto).
    pub fn to_pref(self) -> Option<String> {
        match self {
            Self::Auto => None,
            other => Some(other.id().to_owned()),
        }
    }

    /// Underlying disk-cached [`AmbientBlur`] tier when blurred.
    pub fn ambient_blur(self) -> Option<AmbientBlur> {
        match self {
            Self::Standard => Some(AmbientBlur::Standard),
            Self::Soft => Some(AmbientBlur::Soft),
            Self::Auto | Self::Off => None,
        }
    }

    /// Localized short label for Big Picture Appearance controls.
    pub fn label(self) -> SharedString {
        t(match self {
            Self::Auto => "bigpicture.editor.backdrop_blur_auto",
            Self::Off => "bigpicture.editor.backdrop_blur_off",
            Self::Standard => "bigpicture.editor.backdrop_blur_standard",
            Self::Soft => "bigpicture.editor.backdrop_blur_soft",
        })
    }

    /// Localized 1-line description for Big Picture visual picker cards.
    pub fn description(self) -> SharedString {
        t(match self {
            Self::Auto => "bigpicture.editor.backdrop_blur_auto_desc",
            Self::Off => "bigpicture.editor.backdrop_blur_off_desc",
            Self::Standard => "bigpicture.editor.backdrop_blur_standard_desc",
            Self::Soft => "bigpicture.editor.backdrop_blur_soft_desc",
        })
    }

    /// The Appearance picker's choices, with `current` marked.
    pub fn options(current: Self) -> Vec<PickerOption> {
        Self::ALL
            .into_iter()
            .map(|blur| PickerOption {
                label: blur.label(),
                subtitle: Some(blur.description()),
                selected: blur == current,
                ..Default::default()
            })
            .collect()
    }
}

/// Localized label for an optional artwork opacity percentage (`None` = Auto).
pub fn backdrop_opacity_label(opacity: Option<u8>) -> SharedString {
    match opacity {
        None => t("bigpicture.editor.backdrop_opacity_auto"),
        Some(pct) => SharedString::from(format!("{}%", pct.min(100))),
    }
}

/// Convert a declarative pack's `WallpaperSpec::GameArt { dim, .. }` (clamped
/// `0.0..=0.95` per Desktop `pack_theme.rs`) into an artwork opacity percent.
pub fn pack_dim_to_opacity_pct(dim: f32) -> Option<u8> {
    if !dim.is_finite() {
        return None;
    }
    let clamped = dim.clamp(0.0, 0.95);
    Some(((1.0 - clamped) * 100.0).round().clamp(0.0, 100.0) as u8)
}

/// Extract `(blur_px, dim)` from a pack's optional [`WallpaperSpec`] when it
/// targets game artwork (`WallpaperSpec::GameArt`). Non-art wallpapers return
/// `None` so solid/gradient/image wallpapers stay independent.
pub fn pack_game_art_params(spec: Option<&WallpaperSpec>) -> Option<(Option<f32>, Option<f32>)> {
    match spec {
        Some(WallpaperSpec::GameArt { blur_px, dim }) => Some((*blur_px, *dim)),
        _ => None,
    }
}

/// Which Big Picture view is painting the game artwork backdrop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackdropViewKind {
    Home,
    Library,
    GameDetails { subview: bool },
}

/// Which artwork pipeline feeds the backdrop layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackdropArtSource {
    /// Full-resolution cover-fitted hero artwork (`art_image_cover`).
    Crisp,
    /// Pre-blurred disk-cached ambient artwork (`art::ambient_with_blur`).
    Ambient(AmbientBlur),
}

/// Fully resolved compositing parameters for a Big Picture game artwork layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedBackdropArt {
    pub source: BackdropArtSource,
    /// Opacity applied to the artwork image itself (`0.0..=1.0`).
    pub image_opacity: f32,
    /// Opacity applied to the blurred stand-in while crisp art decodes (`0.0..=1.0`).
    pub fallback_opacity: f32,
    /// Full-screen page-colour veil laid over the artwork (`0.0..=1.0`).
    pub veil_opacity: f32,
    /// Peak opacity of the bottom colour-tint gradient (`0.0..=1.0`, ambient only).
    pub tint_opacity: f32,
}

/// Inputs to [`resolve_backdrop_art`].
#[derive(Debug, Clone, Copy)]
pub struct BackdropArtInputs<'a> {
    pub view: BackdropViewKind,
    pub user_blur: BackdropBlur,
    pub user_opacity: Option<u8>,
    /// Optional `(blur_px, dim)` extracted from `WallpaperSpec::GameArt`.
    pub pack_game_art: Option<(Option<f32>, Option<f32>)>,
    pub reduce_transparency: bool,
    pub bg: Hsla,
    pub inks: &'a [Hsla],
    pub tones: Option<[[u8; 3]; 2]>,
}

/// Opacity of Library's default art layer for art whose blurred copy runs from
/// the first to the second of `tones` (darkest, lightest; `None` for art not
/// measured yet, taken as black to white): the strongest, up to [`ART_OPACITY`],
/// at which `inks` still read on `bg` where only [`VEIL`] shades the art.
pub fn art_opacity(bg: Hsla, inks: &[Hsla], tones: Option<[[u8; 3]; 2]>) -> f32 {
    legible_art_opacity(bg, inks, tones, ART_OPACITY, VEIL)
}

fn legible_art_opacity(
    bg: Hsla,
    inks: &[Hsla],
    tones: Option<[[u8; 3]; 2]>,
    max_opacity: f32,
    veil: f32,
) -> f32 {
    if max_opacity <= 0.0 {
        return 0.0;
    }
    let keep = (1.0 - veil).max(0.05);
    let tones = tones.unwrap_or([[0; 3], [255; 3]]);
    (strongest_legible_weight(bg, inks, tones, max_opacity * keep) / keep).clamp(0.0, max_opacity)
}

/// Resolve only the artwork source (`Crisp` vs `Ambient(blur)`) without needing
/// measured image tones yet.
pub fn resolve_backdrop_source(
    view: BackdropViewKind,
    user_blur: BackdropBlur,
    pack_game_art: Option<(Option<f32>, Option<f32>)>,
) -> BackdropArtSource {
    let effective = if user_blur != BackdropBlur::Auto {
        user_blur
    } else if let Some(blur_px) = pack_game_art.and_then(|(b, _)| b) {
        BackdropBlur::from_pack_blur_px(blur_px)
    } else {
        BackdropBlur::Auto
    };
    match effective {
        BackdropBlur::Off => BackdropArtSource::Crisp,
        BackdropBlur::Standard => BackdropArtSource::Ambient(AmbientBlur::Standard),
        BackdropBlur::Soft => BackdropArtSource::Ambient(AmbientBlur::Soft),
        BackdropBlur::Auto => match view {
            BackdropViewKind::Library => BackdropArtSource::Ambient(AmbientBlur::Standard),
            BackdropViewKind::Home | BackdropViewKind::GameDetails { .. } => {
                BackdropArtSource::Crisp
            }
        },
    }
}

/// Resolve effective blur source, artwork opacity, fallback opacity, veil, and
/// tint for a Big Picture view.
///
/// Precedence: explicit `user_blur` / `user_opacity` > pack `WallpaperSpec::GameArt`
/// defaults > built-in per-view defaults.
pub fn resolve_backdrop_art(input: &BackdropArtInputs<'_>) -> ResolvedBackdropArt {
    let source = resolve_backdrop_source(input.view, input.user_blur, input.pack_game_art);
    let explicit_pct = input.user_opacity.map(|p| p.min(100)).or_else(|| {
        input
            .pack_game_art
            .and_then(|(_, dim)| dim)
            .and_then(pack_dim_to_opacity_pct)
    });

    let is_ambient = matches!(source, BackdropArtSource::Ambient(_));
    let rt_veil = if input.reduce_transparency {
        REDUCE_TRANSPARENCY_VEIL
    } else {
        0.0
    };

    if let Some(pct) = explicit_pct {
        if pct == 0 {
            return ResolvedBackdropArt {
                source,
                image_opacity: 0.0,
                fallback_opacity: 0.0,
                veil_opacity: 0.0,
                tint_opacity: 0.0,
            };
        }
        let requested = f32::from(pct) / 100.0;
        let (image_opacity, veil_opacity) = match input.view {
            BackdropViewKind::Library => {
                let veil = VEIL.max(rt_veil);
                let op = legible_art_opacity(input.bg, input.inks, input.tones, requested, veil);
                (op, veil)
            }
            BackdropViewKind::Home | BackdropViewKind::GameDetails { .. } => (requested, rt_veil),
        };
        let tint_opacity = if is_ambient {
            AMBIENT_TINT_OPACITY * image_opacity
        } else {
            0.0
        };
        return ResolvedBackdropArt {
            source,
            image_opacity,
            fallback_opacity: image_opacity,
            veil_opacity,
            tint_opacity,
        };
    }

    // Auto opacity: preserve exact existing per-view defaults.
    match input.view {
        BackdropViewKind::Home => ResolvedBackdropArt {
            source,
            image_opacity: 1.0,
            fallback_opacity: if is_ambient { 1.0 } else { 0.8 },
            veil_opacity: rt_veil,
            tint_opacity: if is_ambient {
                AMBIENT_TINT_OPACITY
            } else {
                0.0
            },
        },
        BackdropViewKind::Library => {
            let veil = VEIL.max(rt_veil);
            let op = legible_art_opacity(input.bg, input.inks, input.tones, ART_OPACITY, veil);
            ResolvedBackdropArt {
                source,
                image_opacity: op,
                fallback_opacity: op,
                veil_opacity: veil,
                tint_opacity: if is_ambient {
                    AMBIENT_TINT_OPACITY
                } else {
                    0.0
                },
            }
        }
        BackdropViewKind::GameDetails { .. } => ResolvedBackdropArt {
            source,
            image_opacity: 1.0,
            fallback_opacity: if is_ambient { 1.0 } else { 0.75 },
            veil_opacity: rt_veil,
            tint_opacity: if is_ambient {
                AMBIENT_TINT_OPACITY
            } else {
                0.0
            },
        },
    }
}

#[cfg(test)]
#[path = "backdrop_style_tests.rs"]
mod tests;
