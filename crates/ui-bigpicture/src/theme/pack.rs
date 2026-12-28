//! Unified Big Picture declarative pack resolver (`ResolvedBpPack`).
//!
//! Derives all Big Picture surfaces, OSK key colors, glass translucency,
//! dynamic `auto_accent` modes (`off`, `accent_only`, `accent_and_tint`,
//! `full_vivaldi`), active Home layout preset (`HomeLayout::VISIBLE`,
//! preserving deprecation of `Spotlight`/`Carousel`), `CoverStyle` +
//! `expand_focused_cover`, the 3 focus indicator knobs, `launch_splash`,
//! `startup_intro`, and `BpShelfSlot` composition from a shared
//! [`irori_packs::ThemeSeed`] and [`irori_packs::BigPicturePackConfig`],
//! while keeping explicit [`BigPicturePrefs`] user overrides authoritative
//! and enforcing final WCAG 2.1 contrast clamping across every surface.

mod surfaces;

use anyhow::Result;
use gpui_kit::{Hsla, px};
use irori_core::big_picture_prefs::{BigPicturePrefs, LaunchSplashLayout, StartupIntroMode};
use irori_packs::contrast::{
    WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_foreground_for_contrast, composite_over, mix_rgb,
    parse_hex_rgb,
};
use irori_packs::derive::derive_bigpicture_tokens;
use irori_packs::manifest::{
    BigPicturePackConfig, BpAutoAccent, BpCoverStyle, BpFocusStyle, ColoringMode,
    DerivationControls, PackManifest, ThemeModePref, ThemeSeed, WallpaperSpec,
};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, contrast, legible_towards};
use serde::{Deserialize, Serialize};

use crate::backdrop_style::{
    BackdropArtInputs, BackdropBlur, BackdropViewKind, ResolvedBackdropArt,
    pack_dim_to_opacity_pct, pack_game_art_params, resolve_backdrop_art,
};
use crate::colors::Colors;
use crate::layout::{FOCUS_SCALE, HomeLayout};
use crate::shelves::BpShelfSlot;
use crate::theme::{Corners, CoverShape, CoverSize, CoverStyle, Rgb};

/// Visual style of Big Picture's focused-tile highlight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusIndicatorStyle {
    #[default]
    Ring,
    Glow,
    Both,
}

impl FocusIndicatorStyle {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ring" => Some(Self::Ring),
            "glow" => Some(Self::Glow),
            "both" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Ring => "ring",
            Self::Glow => "glow",
            Self::Both => "both",
        }
    }
}

/// Resolved 3 focus indicator knobs (`style`, `scale`, `border_width_px`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedFocusStyle {
    pub style: FocusIndicatorStyle,
    /// Focus scale multiplier clamped to `1.0..=1.35` (default `FOCUS_SCALE = 1.18`).
    pub scale: f32,
    /// Focus border width in pixels clamped to `1.0..=8.0` (default `3.0`).
    pub border_width_px: f32,
}

impl Default for ResolvedFocusStyle {
    fn default() -> Self {
        Self {
            style: FocusIndicatorStyle::Ring,
            scale: FOCUS_SCALE,
            border_width_px: 3.0,
        }
    }
}

impl ResolvedFocusStyle {
    pub fn from_pack(spec: Option<&BpFocusStyle>) -> Self {
        let Some(spec) = spec else {
            return Self::default();
        };
        let style = spec
            .style
            .as_deref()
            .and_then(FocusIndicatorStyle::parse)
            .unwrap_or_default();
        let scale = spec
            .scale
            .filter(|v| v.is_finite())
            .unwrap_or(FOCUS_SCALE)
            .clamp(1.0, 1.35);
        let border_width_px = spec
            .border_width_px
            .filter(|v| v.is_finite())
            .unwrap_or(3.0)
            .clamp(1.0, 8.0);
        Self {
            style,
            scale,
            border_width_px,
        }
    }
}

/// Resolved cover presentation including `expand_focused_cover`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ResolvedCoverStyle {
    pub shape: CoverShape,
    pub size: CoverSize,
    pub corners: Corners,
    pub expand_focused_cover: bool,
}

impl ResolvedCoverStyle {
    /// Narrow `CoverStyle` consumed by `layout::Metrics::styled`.
    pub fn cover_style(self) -> CoverStyle {
        CoverStyle {
            shape: self.shape,
            size: self.size,
            corners: self.corners,
        }
    }
}

/// Explicit user overrides layered on top of a pack's Big Picture defaults.
///
/// Any `Some(...)` field overrides both the pack manifest and `BigPicturePrefs`
/// defaults; `None` falls through to `BigPicturePrefs` and then the pack.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BpUserOverrides {
    pub layout: Option<HomeLayout>,
    pub accent: Option<Rgb>,
    pub cover_shape: Option<CoverShape>,
    pub expand_focused_cover: Option<bool>,
    pub auto_accent: Option<BpAutoAccent>,
    pub launch_splash: Option<LaunchSplashLayout>,
    pub startup_intro: Option<StartupIntroMode>,
    pub shelves: Option<Vec<BpShelfSlot>>,
    pub backdrop_blur: Option<BackdropBlur>,
    pub backdrop_opacity: Option<u8>,
}

/// Inputs required to resolve a [`ResolvedBpPack`] deterministically offline.
#[derive(Debug, Clone)]
pub struct BpPackResolveInput<'a> {
    pub pack_id: &'a str,
    pub seed: &'a ThemeSeed,
    pub bp_config: Option<&'a BigPicturePackConfig>,
    pub controls: &'a DerivationControls,
    pub prefs: &'a BigPicturePrefs,
    pub overrides: &'a BpUserOverrides,
    pub system_dark: Option<bool>,
    /// Optional dominant color extracted from the focused game's cover/hero art.
    pub game_art_accent: Option<Rgb>,
}

/// Fully resolved Big Picture theme, layout, cover, focus, intro/splash, and
/// shelf composition state derived from a declarative pack v2 manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBpPack {
    /// Original palette inputs. Static packs skip per-frame derivation as
    /// long as neither the system palette nor the pinned accent changed.
    pub(crate) palette_source: (Colors, Option<bool>, Option<Rgb>),
    pub pack_id: String,
    pub is_dark: bool,
    /// WCAG-clamped palette across Home, Library, Game Page, Quick Access,
    /// and Overlay surfaces.
    pub colors: Colors,
    /// WCAG-clamped virtual keyboard (OSK) key background.
    pub osk_key: Hsla,
    /// WCAG-clamped virtual keyboard (OSK) key label foreground.
    pub osk_key_foreground: Hsla,
    /// Translucent glass surface color (`alpha == glass_opacity`) whose
    /// composited contrast against `colors.foreground` meets WCAG text contrast.
    pub glass_surface: Hsla,
    /// Clamped global glass opacity in `0.0..=1.0`.
    pub glass_opacity: f32,
    pub auto_accent: BpAutoAccent,
    pub layout: HomeLayout,
    pub sizing: irori_packs::home::HomeSizing,
    pub covers: ResolvedCoverStyle,
    pub focus: ResolvedFocusStyle,
    pub launch_splash: LaunchSplashLayout,
    pub startup_intro: StartupIntroMode,
    pub shelves: Vec<BpShelfSlot>,
    pub font: Option<String>,
    pub background: Option<WallpaperSpec>,
    pub backdrop_blur: BackdropBlur,
    pub backdrop_opacity: Option<u8>,
}

/// The same Home presets shown by the layout picker, in picker order.
pub const CORE_PACK_LAYOUTS: [HomeLayout; HomeLayout::VISIBLE.len()] = HomeLayout::VISIBLE;

impl ResolvedBpPack {
    /// Resolve a `layout_preset` string strictly against [`HomeLayout::VISIBLE`],
    /// preserving the deprecation of `Spotlight` and `Carousel` by normalizing
    /// them (and unknown IDs) to [`HomeLayout::Cinema`].
    pub fn resolve_layout_preset(raw: Option<&str>) -> HomeLayout {
        let Some(id) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return HomeLayout::default();
        };
        let lower = id.to_ascii_lowercase();
        match HomeLayout::from_id(&lower) {
            Some(layout) if HomeLayout::VISIBLE.contains(&layout) => layout,
            _ => HomeLayout::default(),
        }
    }

    /// Resolve a declarative [`PackManifest`] using its embedded `ThemeSeed`
    /// (or a sensible dark fallback seed if the manifest has no `seed`).
    pub fn from_manifest(
        manifest: &PackManifest,
        base_colors: Colors,
        prefs: &BigPicturePrefs,
        overrides: &BpUserOverrides,
        system_dark: Option<bool>,
        game_art_accent: Option<Rgb>,
    ) -> Result<Self> {
        let fallback_seed = default_seed();
        let seed = manifest.bigpicture_seed().unwrap_or(&fallback_seed);
        let controls = manifest.controls.as_ref().cloned().unwrap_or_default();
        Self::resolve(
            base_colors,
            BpPackResolveInput {
                pack_id: &manifest.id,
                seed,
                bp_config: manifest.bigpicture.as_ref(),
                controls: &controls,
                prefs,
                overrides,
                system_dark,
                game_art_accent,
            },
        )
    }

    /// Derive a fully WCAG-clamped [`ResolvedBpPack`] from explicit inputs.
    pub fn resolve(base_colors: Colors, input: BpPackResolveInput<'_>) -> Result<Self> {
        let bp = input.bp_config;
        let auto_accent = resolve_auto_accent(bp, input.prefs, input.overrides);
        let game_hex = input.game_art_accent.map(Rgb::hex);

        // Configure derivation controls according to the active `BpAutoAccent` mode.
        let mut effective_controls = input.controls.clone();
        let derive_game_hex = match auto_accent {
            BpAutoAccent::Off => None,
            BpAutoAccent::AccentOnly => {
                effective_controls.accent_from_game_art = true;
                game_hex.as_deref()
            }
            BpAutoAccent::AccentAndTint => {
                effective_controls.accent_from_game_art = true;
                effective_controls.coloring_mode = ColoringMode::TintedChrome;
                game_hex.as_deref()
            }
            BpAutoAccent::FullVivaldi => {
                effective_controls.accent_from_game_art = true;
                effective_controls.coloring_mode = ColoringMode::TintedSurfaces;
                game_hex.as_deref()
            }
        };

        // Explicit user accent override takes precedence over pack accent.
        // In dynamic auto_accent modes with game art present, do not let a static
        // pack accent override suppress the dynamic game-art accent unless the
        // user explicitly pinned `overrides.accent`.
        let mut effective_bp = bp.cloned().unwrap_or_default();
        if let Some(user_accent) = input.overrides.accent {
            effective_bp.accent = Some(user_accent.hex());
        } else if auto_accent != BpAutoAccent::Off && game_hex.is_some() {
            effective_bp.accent = None;
        }

        let derived = derive_bigpicture_tokens(
            input.seed,
            Some(&effective_bp),
            &effective_controls,
            input.system_dark,
            derive_game_hex,
        )?;

        let bg_rgb = parse_hex_rgb(&derived.background)?;
        let raw_surface_rgb = parse_hex_rgb(&derived.surface)?;
        let raw_fg_rgb = parse_hex_rgb(&derived.foreground)?;
        let raw_accent_rgb = parse_hex_rgb(&derived.accent)?;
        let raw_osk_rgb = parse_hex_rgb(&derived.osk_key)?;

        // Apply progressive tinting across surfaces for `AccentAndTint` and
        // `FullVivaldi` when game art is available (and no explicit user accent
        // locked the palette to off).
        let (bg_rgb, surface_rgb, muted_rgb, border_rgb, osk_rgb) = apply_auto_accent_tinting(
            auto_accent,
            derived.is_dark,
            bg_rgb,
            raw_surface_rgb,
            raw_osk_rgb,
            input.game_art_accent.map(|c| (c.0[0], c.0[1], c.0[2])),
            raw_accent_rgb,
        );

        let covers = resolve_covers(
            bp.and_then(|b| b.covers.as_ref()),
            input.prefs,
            input.overrides,
        );
        let focus = ResolvedFocusStyle::from_pack(bp.and_then(|b| b.focus.as_ref()));
        let layout = resolve_layout(bp, input.overrides);
        let launch_splash = resolve_launch_splash(bp, input.prefs, input.overrides);
        let startup_intro = resolve_startup_intro(bp, input.prefs, input.overrides);
        let shelves = resolve_shelves(bp, input.overrides);

        let (mut colors, osk_key, osk_key_foreground, glass_surface) = build_clamped_surfaces(
            base_colors,
            SurfaceBuildInputs {
                is_dark: derived.is_dark,
                bg: bg_rgb,
                surface: surface_rgb,
                muted: muted_rgb,
                border: border_rgb,
                fg: raw_fg_rgb,
                accent: raw_accent_rgb,
                highlight: (input.seed.highlight.is_some() && input.overrides.accent.is_none())
                    .then(|| parse_hex_rgb(&derived.highlight))
                    .transpose()?,
                osk_key: osk_rgb,
                glass_opacity: derived.glass_opacity,
                corners: covers.corners,
            },
        );

        surfaces::apply(
            &mut colors,
            bp,
            osk_rgb,
            osk_key_foreground,
            derived.glass_opacity,
        );

        let background = bp.and_then(|b| b.background.clone());
        let pack_art = pack_game_art_params(background.as_ref());
        let backdrop_blur = resolve_pack_backdrop_blur(pack_art, input.prefs, input.overrides);
        let backdrop_opacity =
            resolve_pack_backdrop_opacity(pack_art, input.prefs, input.overrides);

        Ok(Self {
            palette_source: (base_colors, input.system_dark, input.overrides.accent),
            pack_id: input.pack_id.to_owned(),
            is_dark: derived.is_dark,
            colors,
            osk_key,
            osk_key_foreground,
            glass_surface,
            glass_opacity: derived.glass_opacity,
            auto_accent,
            layout,
            sizing: bp
                .map(irori_packs::home::HomeSizing::parse)
                .unwrap_or_default(),
            covers,
            focus,
            launch_splash,
            startup_intro,
            shelves,
            font: bp.and_then(|b| b.font.clone()),
            background,
            backdrop_blur,
            backdrop_opacity,
        })
    }

    /// Resolve game artwork backdrop compositing parameters for `view` using
    /// this pack's resolved blur/opacity settings and WCAG-clamped palette.
    pub fn resolve_backdrop_art(
        &self,
        view: BackdropViewKind,
        reduce_transparency: bool,
        tones: Option<[[u8; 3]; 2]>,
    ) -> ResolvedBackdropArt {
        resolve_backdrop_art(&BackdropArtInputs {
            view,
            user_blur: self.backdrop_blur,
            user_opacity: self.backdrop_opacity,
            pack_game_art: None,
            reduce_transparency,
            bg: self.colors.background,
            inks: &[self.colors.foreground, self.colors.muted_foreground],
            tones,
        })
    }
}

fn default_seed() -> ThemeSeed {
    ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".to_owned(),
        surface: "#1c1824".to_owned(),
        foreground: "#f3effa".to_owned(),
        accent: "#ff6b2c".to_owned(),
        highlight: None,
    }
}

fn resolve_auto_accent(
    bp: Option<&BigPicturePackConfig>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> BpAutoAccent {
    if let Some(explicit) = overrides.auto_accent {
        return explicit;
    }
    let pack_mode = bp.and_then(|b| b.auto_accent).unwrap_or(BpAutoAccent::Off);
    if prefs.auto_accent {
        match pack_mode {
            BpAutoAccent::Off => BpAutoAccent::AccentOnly,
            richer => richer,
        }
    } else {
        pack_mode
    }
}

fn resolve_covers(
    pack_covers: Option<&BpCoverStyle>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> ResolvedCoverStyle {
    let shape = overrides
        .cover_shape
        .or_else(|| prefs.cover_shape.as_deref().and_then(CoverShape::from_id))
        .or_else(|| {
            pack_covers
                .and_then(|c| c.shape.as_deref())
                .and_then(CoverShape::from_id)
        })
        .unwrap_or_default();

    let size = pack_covers
        .and_then(|c| c.size.as_deref())
        .and_then(parse_cover_size)
        .unwrap_or_default();

    let corners = pack_covers
        .and_then(|c| c.corners.as_deref())
        .and_then(parse_corners)
        .unwrap_or_default();

    let expand_focused_cover = overrides.expand_focused_cover.unwrap_or_else(|| {
        if prefs.expand_focused_cover {
            true
        } else {
            pack_covers
                .and_then(|c| c.expand_focused_cover)
                .unwrap_or(false)
        }
    });

    ResolvedCoverStyle {
        shape,
        size,
        corners,
        expand_focused_cover,
    }
}

fn parse_cover_size(raw: &str) -> Option<CoverSize> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "small" => Some(CoverSize::Small),
        "medium" => Some(CoverSize::Medium),
        "large" => Some(CoverSize::Large),
        _ => None,
    }
}

fn parse_corners(raw: &str) -> Option<Corners> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sharp" => Some(Corners::Sharp),
        "rounded" => Some(Corners::Rounded),
        "round" => Some(Corners::Round),
        _ => None,
    }
}

fn resolve_layout(bp: Option<&BigPicturePackConfig>, overrides: &BpUserOverrides) -> HomeLayout {
    if let Some(user_layout) = overrides.layout {
        return if HomeLayout::VISIBLE.contains(&user_layout) {
            user_layout
        } else {
            HomeLayout::default()
        };
    }
    ResolvedBpPack::resolve_layout_preset(bp.and_then(|b| b.layout_preset.as_deref()))
}

fn parse_launch_splash(raw: &str) -> Option<LaunchSplashLayout> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "centred" | "centered" => Some(LaunchSplashLayout::Centred),
        "cinema" => Some(LaunchSplashLayout::Cinema),
        "off" => Some(LaunchSplashLayout::Off),
        _ => None,
    }
}

fn parse_startup_intro(raw: &str) -> Option<StartupIntroMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "voice_and_chime" => Some(StartupIntroMode::VoiceAndChime),
        "chime_only" => Some(StartupIntroMode::ChimeOnly),
        "visual_only" => Some(StartupIntroMode::VisualOnly),
        "off" => Some(StartupIntroMode::Off),
        _ => None,
    }
}

fn resolve_launch_splash(
    bp: Option<&BigPicturePackConfig>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> LaunchSplashLayout {
    if let Some(explicit) = overrides.launch_splash {
        return explicit;
    }
    if prefs.launch_splash != LaunchSplashLayout::default() {
        return prefs.launch_splash;
    }
    bp.and_then(|b| b.extra.get("launch_splash"))
        .and_then(|v| v.as_str())
        .and_then(parse_launch_splash)
        .unwrap_or(prefs.launch_splash)
}

fn resolve_startup_intro(
    bp: Option<&BigPicturePackConfig>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> StartupIntroMode {
    if let Some(explicit) = overrides.startup_intro {
        return explicit;
    }
    if prefs.startup_intro != StartupIntroMode::default() {
        return prefs.startup_intro;
    }
    bp.and_then(|b| b.extra.get("startup_intro"))
        .and_then(|v| v.as_str())
        .and_then(parse_startup_intro)
        .unwrap_or(prefs.startup_intro)
}

fn resolve_shelves(
    bp: Option<&BigPicturePackConfig>,
    overrides: &BpUserOverrides,
) -> Vec<BpShelfSlot> {
    if let Some(user_shelves) = &overrides.shelves {
        return user_shelves.clone();
    }
    if let Some(pack_shelves) = bp.and_then(|b| b.shelves.as_ref()) {
        let parsed = BpShelfSlot::parse_list(pack_shelves.iter().map(String::as_str));
        if !parsed.is_empty() {
            return parsed;
        }
    }
    BpShelfSlot::default_slots()
}

fn resolve_pack_backdrop_blur(
    pack_art: Option<(Option<f32>, Option<f32>)>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> BackdropBlur {
    if let Some(explicit) = overrides.backdrop_blur {
        return explicit;
    }
    let from_prefs = BackdropBlur::from_pref(prefs.backdrop_blur.as_deref());
    if from_prefs != BackdropBlur::Auto {
        return from_prefs;
    }
    pack_art
        .and_then(|(blur_px, _)| blur_px)
        .map(BackdropBlur::from_pack_blur_px)
        .unwrap_or(BackdropBlur::Auto)
}

fn resolve_pack_backdrop_opacity(
    pack_art: Option<(Option<f32>, Option<f32>)>,
    prefs: &BigPicturePrefs,
    overrides: &BpUserOverrides,
) -> Option<u8> {
    overrides
        .backdrop_opacity
        .map(|p| p.min(100))
        .or_else(|| prefs.backdrop_opacity.map(|p| p.min(100)))
        .or_else(|| {
            pack_art
                .and_then(|(_, dim)| dim)
                .and_then(pack_dim_to_opacity_pct)
        })
}

type RgbTuple = (u8, u8, u8);

fn apply_auto_accent_tinting(
    mode: BpAutoAccent,
    is_dark: bool,
    bg: RgbTuple,
    surface: RgbTuple,
    osk: RgbTuple,
    game_art: Option<RgbTuple>,
    accent: RgbTuple,
) -> (RgbTuple, RgbTuple, RgbTuple, RgbTuple, RgbTuple) {
    let anchor = if is_dark { (255, 255, 255) } else { (0, 0, 0) };
    let base_muted = mix_rgb(bg, surface, 0.55);
    let base_border = mix_rgb(surface, anchor, 0.16);
    let Some(tint) = game_art else {
        return (bg, surface, base_muted, base_border, osk);
    };
    match mode {
        BpAutoAccent::Off | BpAutoAccent::AccentOnly => (bg, surface, base_muted, base_border, osk),
        BpAutoAccent::AccentAndTint => {
            let tinted_surface = mix_rgb(surface, tint, if is_dark { 0.14 } else { 0.08 });
            let tinted_muted = mix_rgb(base_muted, tint, if is_dark { 0.10 } else { 0.06 });
            let tinted_border = mix_rgb(tinted_surface, accent, 0.28);
            let tinted_osk = mix_rgb(osk, tint, if is_dark { 0.12 } else { 0.07 });
            (bg, tinted_surface, tinted_muted, tinted_border, tinted_osk)
        }
        BpAutoAccent::FullVivaldi => {
            let tinted_bg = mix_rgb(bg, tint, if is_dark { 0.16 } else { 0.09 });
            let tinted_surface = mix_rgb(surface, tint, if is_dark { 0.24 } else { 0.14 });
            let tinted_muted = mix_rgb(tinted_bg, tint, if is_dark { 0.20 } else { 0.12 });
            let tinted_border = mix_rgb(tinted_surface, accent, 0.36);
            let tinted_osk = mix_rgb(osk, tint, if is_dark { 0.22 } else { 0.12 });
            (
                tinted_bg,
                tinted_surface,
                tinted_muted,
                tinted_border,
                tinted_osk,
            )
        }
    }
}

struct SurfaceBuildInputs {
    is_dark: bool,
    bg: RgbTuple,
    surface: RgbTuple,
    muted: RgbTuple,
    border: RgbTuple,
    fg: RgbTuple,
    accent: RgbTuple,
    highlight: Option<RgbTuple>,
    osk_key: RgbTuple,
    glass_opacity: f32,
    corners: Corners,
}

fn rgb_to_hsla((r, g, b): RgbTuple) -> Hsla {
    Rgb([r, g, b]).hsla()
}

fn rgba_to_hsla((r, g, b, a): (u8, u8, u8, u8)) -> Hsla {
    Rgb([r, g, b]).hsla().opacity(f32::from(a) / 255.)
}

fn build_clamped_surfaces(
    mut colors: Colors,
    input: SurfaceBuildInputs,
) -> (Colors, Hsla, Hsla, Hsla) {
    match input.corners {
        Corners::Sharp => {
            colors.radius = px(0.);
            colors.radius_lg = px(0.);
        }
        Corners::Rounded => {}
        Corners::Round => {
            colors.radius = px(10.);
            colors.radius_lg = px(20.);
        }
    }

    let bg = input.bg;
    let surface = input.surface;
    let muted = input.muted;

    let accent_safe = adjust_foreground_for_contrast(input.accent, bg, WCAG_UI_MIN);
    let fg_on_bg = adjust_foreground_for_contrast(input.fg, bg, WCAG_TEXT_MIN);
    let fg_on_surface = adjust_foreground_for_contrast(fg_on_bg, surface, WCAG_TEXT_MIN);
    let fg_safe = adjust_foreground_for_contrast(fg_on_surface, muted, WCAG_TEXT_MIN);

    let muted_fg_raw = mix_rgb(fg_safe, bg, 0.32);
    let muted_fg = adjust_foreground_for_contrast(
        adjust_foreground_for_contrast(muted_fg_raw, bg, WCAG_TEXT_MIN),
        muted,
        WCAG_TEXT_MIN,
    );
    let primary_fg_base = if input.is_dark {
        (16, 12, 10)
    } else {
        (255, 255, 255)
    };
    let primary_fg = adjust_foreground_for_contrast(primary_fg_base, accent_safe, WCAG_TEXT_MIN);

    let osk_fg = adjust_foreground_for_contrast(fg_safe, input.osk_key, WCAG_TEXT_MIN);

    // Glass surface composited over `bg` at `glass_opacity` must keep `fg_safe`
    // legible at >= WCAG_TEXT_MIN across overlays and drawers.
    let glass_alpha = (input.glass_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let glass_rgba = (surface.0, surface.1, surface.2, glass_alpha);
    let composited_glass = composite_over(glass_rgba, bg);
    let fg_final = adjust_foreground_for_contrast(fg_safe, composited_glass, WCAG_TEXT_MIN);

    colors.background = rgb_to_hsla(bg);
    colors.popover = rgb_to_hsla(surface);
    colors.muted = rgb_to_hsla(muted);
    colors.border = rgb_to_hsla(input.border);
    colors.foreground = rgb_to_hsla(fg_final);
    colors.muted_foreground = rgb_to_hsla(muted_fg);
    colors.primary = rgb_to_hsla(accent_safe);
    colors.primary_foreground = rgb_to_hsla(primary_fg);

    // Final GPUI-space contrast clamp across all surfaces (covers any rounding
    // delta between integer sRGB and f32 Hsla, plus semantic status colors).
    let toward = if contrast(gpui_kit::white(), colors.background)
        >= contrast(gpui_kit::black(), colors.background)
    {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    let surfaces = [
        colors.background,
        colors.popover,
        colors.muted,
        rgb_to_hsla(composited_glass),
    ];
    colors.foreground = legible_towards(colors.foreground, &surfaces, TEXT_CONTRAST, toward);
    colors.muted_foreground =
        legible_towards(colors.muted_foreground, &surfaces, TEXT_CONTRAST, toward);
    colors.primary = legible_towards(colors.primary, &[colors.background], ICON_CONTRAST, toward);
    // Check explicit focus colors against the final tinted panels. With no highlight
    // or a pinned personal accent the ring continues to follow the button color.
    colors.ring = input.highlight.map_or(colors.primary, |ring| {
        legible_towards(rgb_to_hsla(ring), &surfaces, ICON_CONTRAST, toward)
    });
    let on_primary = if contrast(gpui_kit::white(), colors.primary)
        >= contrast(gpui_kit::black(), colors.primary)
    {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    colors.primary_foreground = legible_towards(
        colors.primary_foreground,
        &[colors.primary],
        TEXT_CONTRAST,
        on_primary,
    );
    for sem in [
        &mut colors.danger,
        &mut colors.red,
        &mut colors.green,
        &mut colors.blue,
        &mut colors.info,
        &mut colors.yellow,
        &mut colors.magenta,
    ] {
        *sem = legible_towards(*sem, &[colors.background], ICON_CONTRAST, toward);
    }

    let osk_key_hsla = rgb_to_hsla(input.osk_key);
    let osk_toward =
        if contrast(gpui_kit::white(), osk_key_hsla) >= contrast(gpui_kit::black(), osk_key_hsla) {
            gpui_kit::white()
        } else {
            gpui_kit::black()
        };
    let osk_fg_hsla = legible_towards(
        rgb_to_hsla(osk_fg),
        &[osk_key_hsla],
        TEXT_CONTRAST,
        osk_toward,
    );
    let glass_surface_hsla = rgba_to_hsla(glass_rgba);

    (colors, osk_key_hsla, osk_fg_hsla, glass_surface_hsla)
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
