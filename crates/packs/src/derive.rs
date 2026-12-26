//! Pure-Rust Vivaldi-inspired theme derivation (`vivaldi_derive`) with zero GPUI
//! dependencies and `#RRGGBBAA`-aware WCAG contrast enforcement.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::contrast::{
    WCAG_ENHANCED_TEXT_MIN, WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_foreground_for_contrast,
    adjust_rgba_for_contrast, effective_contrast_ratio, format_hex_rgb, format_hex_rgba,
    hsl_to_rgb, mix_rgb, parse_hex_rgb, parse_hex_rgba, rgb_to_hsl,
};
use crate::manifest::{
    BigPicturePackConfig, BpAutoAccent, ColoringMode, DerivationControls, DesktopPackConfig,
    ThemeModePref, ThemeSeed,
};

/// Resolved desktop theme tokens produced by [`vivaldi_derive`].
///
/// Pure data ready for Wave 2 wiring into `gpui_kit::component::ThemeConfig`
/// without `irori-packs` depending on GPUI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivedDesktopTheme {
    pub is_dark: bool,
    pub coloring_mode: ColoringMode,
    pub effective_accent: String,
    pub effective_highlight: String,
    pub min_text_contrast: f64,
    pub min_ui_contrast: f64,
    /// Map of `ThemeConfig.colors` token keys (matching `assets/themes/irori.json`).
    pub colors: BTreeMap<String, String>,
    pub radius: f32,
    pub radius_lg: f32,
    pub border_width: f32,
    pub typography_scale: f32,
    pub glass_opacity: f32,
    pub glass_blur_px: f32,
    pub sidebar_style: Option<String>,
    pub hero_backdrop: Option<String>,
    pub hero_dim: f32,
    pub hero_blur_px: f32,
    pub card_density: Option<String>,
    pub card_radius: f32,
    pub card_hover_lift: f32,
}

/// Resolved Big Picture tokens derived from a shared [`ThemeSeed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivedBigPictureTheme {
    pub is_dark: bool,
    pub background: String,
    pub surface: String,
    pub foreground: String,
    pub accent: String,
    pub highlight: String,
    pub osk_key: String,
    pub osk_key_foreground: String,
    pub glass_opacity: f32,
    pub auto_accent: BpAutoAccent,
}

/// Derive a full WCAG-verified desktop token palette from a [`ThemeSeed`],
/// [`DerivationControls`], and optional [`DesktopPackConfig`] overrides.
pub fn vivaldi_derive(
    seed: &ThemeSeed,
    controls: &DerivationControls,
    desktop: Option<&DesktopPackConfig>,
    system_dark: Option<bool>,
    game_art_accent: Option<&str>,
) -> Result<DerivedDesktopTheme> {
    let seed_dark = seed.resolved_is_dark()?;
    let is_dark = if controls.prioritize_system_scheme {
        system_dark.unwrap_or(seed_dark)
    } else {
        match seed.mode {
            ThemeModePref::Auto => system_dark.unwrap_or(seed_dark),
            ThemeModePref::Dark => true,
            ThemeModePref::Light => false,
        }
    };

    let (raw_bg, raw_surface, raw_fg) = if is_dark == seed_dark {
        (
            parse_hex_rgb(&seed.background)?,
            parse_hex_rgb(&seed.surface)?,
            parse_hex_rgb(&seed.foreground)?,
        )
    } else {
        invert_scheme_triad(
            parse_hex_rgb(&seed.background)?,
            parse_hex_rgb(&seed.surface)?,
            parse_hex_rgb(&seed.foreground)?,
            is_dark,
        )
    };

    let base_accent_hex = if controls.accent_from_game_art {
        game_art_accent.unwrap_or(&seed.accent)
    } else {
        &seed.accent
    };
    let raw_accent = apply_saturation_cap(
        parse_hex_rgb(base_accent_hex)?,
        controls.accent_saturation_cap,
    );
    let raw_highlight = apply_saturation_cap(
        parse_hex_rgb(seed.effective_highlight())?,
        controls.accent_saturation_cap,
    );

    let boost = f64::from(controls.contrast_boost.clamp(0.0, 1.0));
    let min_text = WCAG_TEXT_MIN + (WCAG_ENHANCED_TEXT_MIN - WCAG_TEXT_MIN) * boost;
    let min_ui = WCAG_UI_MIN + (WCAG_TEXT_MIN - WCAG_UI_MIN) * boost;

    let mut colors = build_base_palette(PaletteInputs {
        is_dark,
        mode: controls.coloring_mode,
        bg: raw_bg,
        surface: raw_surface,
        fg: raw_fg,
        accent: raw_accent,
        highlight: raw_highlight,
        boost,
        min_text,
        min_ui,
    });

    if let Some(cfg) = desktop {
        apply_desktop_overrides(&mut colors, cfg);
    }

    enforce_palette_contrast(&mut colors, min_text, min_ui)?;

    let effective_accent = colors
        .get("primary.background")
        .cloned()
        .unwrap_or_else(|| format_hex_rgb(raw_accent));
    let effective_highlight = colors
        .get("ring")
        .cloned()
        .unwrap_or_else(|| format_hex_rgb(raw_highlight));

    let (radius, radius_lg, border_width, typography_scale) = resolve_geometry(desktop);
    let (glass_opacity, glass_blur_px) = resolve_glass(desktop, is_dark);
    let sidebar_style = desktop.and_then(|d| {
        d.sidebar
            .as_ref()
            .and_then(|s| s.style.clone())
            .or_else(|| d.layout.as_ref().and_then(|l| l.sidebar_style.clone()))
    });
    let (hero_backdrop, hero_dim, hero_blur_px) = resolve_hero(desktop);
    let (card_density, card_radius, card_hover_lift) = resolve_card(desktop, radius);

    Ok(DerivedDesktopTheme {
        is_dark,
        coloring_mode: controls.coloring_mode,
        effective_accent,
        effective_highlight,
        min_text_contrast: min_text,
        min_ui_contrast: min_ui,
        colors,
        radius,
        radius_lg,
        border_width,
        typography_scale,
        glass_opacity,
        glass_blur_px,
        sidebar_style,
        hero_backdrop,
        hero_dim,
        hero_blur_px,
        card_density,
        card_radius,
        card_hover_lift,
    })
}

/// Derive WCAG-verified Big Picture tokens from a shared [`ThemeSeed`].
pub fn derive_bigpicture_tokens(
    seed: &ThemeSeed,
    bp: Option<&BigPicturePackConfig>,
    controls: &DerivationControls,
    system_dark: Option<bool>,
    game_art_accent: Option<&str>,
) -> Result<DerivedBigPictureTheme> {
    let derived = vivaldi_derive(seed, controls, None, system_dark, game_art_accent)?;
    let bg_rgba = parse_hex_rgba(
        derived
            .colors
            .get("background")
            .map(String::as_str)
            .unwrap_or(&seed.background),
    )?;
    let surface_hex = bp
        .and_then(|b| b.surface.as_deref())
        .or_else(|| derived.colors.get("panel.background").map(String::as_str))
        .unwrap_or(&seed.surface);
    let surface_rgba = parse_hex_rgba(surface_hex)?;
    let fg_rgba = parse_hex_rgba(
        derived
            .colors
            .get("foreground")
            .map(String::as_str)
            .unwrap_or(&seed.foreground),
    )?;
    let fg_safe = adjust_rgba_for_contrast(fg_rgba, bg_rgba, derived.min_text_contrast);

    let accent_hex = bp
        .and_then(|b| b.accent.as_deref())
        .unwrap_or(&derived.effective_accent);
    let accent_rgba = parse_hex_rgba(accent_hex)?;
    let accent_safe = adjust_rgba_for_contrast(accent_rgba, bg_rgba, derived.min_ui_contrast);

    let osk_key_rgba = if let Some(osk) = bp.and_then(|b| b.osk_key.as_deref()) {
        parse_hex_rgba(osk)?
    } else {
        let base_rgb = (surface_rgba.0, surface_rgba.1, surface_rgba.2);
        let lifted = if derived.is_dark {
            mix_rgb(base_rgb, (255, 255, 255), 0.08)
        } else {
            mix_rgb(base_rgb, (0, 0, 0), 0.06)
        };
        (lifted.0, lifted.1, lifted.2, 255)
    };
    let osk_fg_safe = adjust_rgba_for_contrast(fg_safe, osk_key_rgba, derived.min_text_contrast);

    Ok(DerivedBigPictureTheme {
        is_dark: derived.is_dark,
        background: format_hex_rgba(bg_rgba),
        surface: format_hex_rgba(surface_rgba),
        foreground: format_hex_rgba(fg_safe),
        accent: format_hex_rgba(accent_safe),
        highlight: derived.effective_highlight,
        osk_key: format_hex_rgba(osk_key_rgba),
        osk_key_foreground: format_hex_rgba(osk_fg_safe),
        glass_opacity: bp
            .and_then(|b| b.glass_opacity)
            .unwrap_or(derived.glass_opacity)
            .clamp(0.0, 1.0),
        auto_accent: bp.and_then(|b| b.auto_accent).unwrap_or_default(),
    })
}

fn apply_saturation_cap(rgb: (u8, u8, u8), cap: Option<f32>) -> (u8, u8, u8) {
    let Some(cap) = cap else {
        return rgb;
    };
    let (h, s, l) = rgb_to_hsl(rgb);
    let max_s = f64::from(cap.clamp(0.0, 1.0));
    if s <= max_s {
        rgb
    } else {
        hsl_to_rgb(h, max_s, l)
    }
}

type Rgb = (u8, u8, u8);
type RgbTriad = (Rgb, Rgb, Rgb);

fn invert_scheme_triad(bg: Rgb, surface: Rgb, fg: Rgb, target_dark: bool) -> RgbTriad {
    let (h_bg, s_bg, _) = rgb_to_hsl(bg);
    let (h_surf, s_surf, _) = rgb_to_hsl(surface);
    let (h_fg, s_fg, _) = rgb_to_hsl(fg);
    if target_dark {
        (
            hsl_to_rgb(h_bg, (s_bg * 0.7).min(0.28), 0.08),
            hsl_to_rgb(h_surf, (s_surf * 0.7).min(0.30), 0.13),
            hsl_to_rgb(h_fg, (s_fg * 0.4).min(0.18), 0.94),
        )
    } else {
        (
            hsl_to_rgb(h_bg, (s_bg * 0.6).min(0.22), 0.95),
            hsl_to_rgb(h_surf, (s_surf * 0.6).min(0.20), 0.99),
            hsl_to_rgb(h_fg, (s_fg * 0.4).min(0.18), 0.12),
        )
    }
}

struct PaletteInputs {
    is_dark: bool,
    mode: ColoringMode,
    bg: (u8, u8, u8),
    surface: (u8, u8, u8),
    fg: (u8, u8, u8),
    accent: (u8, u8, u8),
    highlight: (u8, u8, u8),
    boost: f64,
    min_text: f64,
    min_ui: f64,
}

fn build_base_palette(input: PaletteInputs) -> BTreeMap<String, String> {
    let PaletteInputs {
        is_dark,
        mode,
        bg,
        surface,
        fg,
        accent,
        highlight,
        boost,
        min_text,
        min_ui,
    } = input;
    let anchor = if is_dark { (255, 255, 255) } else { (0, 0, 0) };
    let shade = if is_dark { (0, 0, 0) } else { (255, 255, 255) };

    let (chrome_bg, panel_bg, popover_bg, secondary_bg, muted_bg, border_rgb) = match mode {
        ColoringMode::NeutralChrome => {
            let chrome = mix_rgb(bg, shade, if is_dark { 0.25 } else { 0.04 });
            let popover = mix_rgb(surface, anchor, if is_dark { 0.04 } else { 0.0 });
            let secondary = mix_rgb(bg, surface, 0.75);
            let muted = mix_rgb(bg, surface, 0.55);
            let border = mix_rgb(surface, anchor, 0.12 + 0.14 * boost);
            (chrome, surface, popover, secondary, muted, border)
        }
        ColoringMode::TintedChrome => {
            let chrome = mix_rgb(bg, accent, if is_dark { 0.14 } else { 0.10 });
            let popover = mix_rgb(surface, anchor, if is_dark { 0.04 } else { 0.0 });
            let secondary = mix_rgb(surface, accent, 0.05);
            let muted = mix_rgb(bg, surface, 0.55);
            let border = mix_rgb(surface, accent, 0.24 + 0.14 * boost);
            (chrome, surface, popover, secondary, muted, border)
        }
        ColoringMode::AccentOnChrome => {
            let chrome = ensure_achievable_bg_for_text(
                mix_rgb(accent, bg, if is_dark { 0.18 } else { 0.10 }),
                is_dark,
                min_text,
            );
            let popover = mix_rgb(surface, anchor, if is_dark { 0.04 } else { 0.0 });
            let secondary = mix_rgb(surface, accent, 0.08);
            let muted = mix_rgb(bg, surface, 0.55);
            let border = mix_rgb(surface, accent, 0.30 + 0.15 * boost);
            (chrome, surface, popover, secondary, muted, border)
        }
        ColoringMode::TintedSurfaces => {
            let chrome = mix_rgb(bg, accent, if is_dark { 0.16 } else { 0.12 });
            let panel = mix_rgb(surface, accent, if is_dark { 0.14 } else { 0.10 });
            let popover = mix_rgb(panel, anchor, if is_dark { 0.04 } else { 0.0 });
            let secondary = mix_rgb(surface, accent, if is_dark { 0.18 } else { 0.14 });
            let muted = mix_rgb(bg, accent, if is_dark { 0.10 } else { 0.08 });
            let border = mix_rgb(panel, accent, 0.28 + 0.15 * boost);
            (chrome, panel, popover, secondary, muted, border)
        }
    };

    let accent_safe = ensure_achievable_bg_for_text(
        adjust_foreground_for_contrast(accent, bg, min_ui),
        is_dark,
        min_text,
    );
    let highlight_safe = adjust_foreground_for_contrast(highlight, bg, min_ui);
    let fg_safe = adjust_foreground_for_contrast(fg, bg, min_text);
    let muted_fg = adjust_foreground_for_contrast(mix_rgb(fg_safe, bg, 0.35), muted_bg, min_text);
    let primary_fg = adjust_foreground_for_contrast(
        if is_dark {
            (16, 12, 10)
        } else {
            (255, 255, 255)
        },
        accent_safe,
        min_text,
    );
    let sidebar_fg = adjust_foreground_for_contrast(fg_safe, chrome_bg, min_text);
    let sidebar_accent_bg = mix_rgb(chrome_bg, anchor, if is_dark { 0.12 } else { 0.10 });
    let sidebar_accent_fg = adjust_foreground_for_contrast(fg_safe, sidebar_accent_bg, min_text);
    let accent_surface = mix_rgb(surface, accent_safe, 0.20);
    let accent_surface_fg = adjust_foreground_for_contrast(fg_safe, accent_surface, min_text);
    let primary_hover = mix_rgb(accent_safe, anchor, 0.10);
    let primary_active = mix_rgb(accent_safe, shade, 0.10);
    let secondary_hover = mix_rgb(secondary_bg, anchor, 0.06);
    let secondary_active = mix_rgb(secondary_bg, anchor, 0.12);
    let link_rgb = adjust_foreground_for_contrast(highlight_safe, bg, min_text);

    let mut map = BTreeMap::new();
    let entries: [(&str, String); 30] = [
        ("background", format_hex_rgb(bg)),
        ("foreground", format_hex_rgb(fg_safe)),
        ("border", format_hex_rgb(border_rgb)),
        ("window.border", format_hex_rgb(border_rgb)),
        ("input.border", format_hex_rgb(border_rgb)),
        ("ring", format_hex_rgb(highlight_safe)),
        ("caret", format_hex_rgb(highlight_safe)),
        ("accent.background", format_hex_rgb(accent_surface)),
        ("accent.foreground", format_hex_rgb(accent_surface_fg)),
        ("primary.background", format_hex_rgb(accent_safe)),
        ("primary.foreground", format_hex_rgb(primary_fg)),
        ("primary.hover.background", format_hex_rgb(primary_hover)),
        ("primary.active.background", format_hex_rgb(primary_active)),
        ("secondary.background", format_hex_rgb(secondary_bg)),
        ("secondary.foreground", format_hex_rgb(fg_safe)),
        (
            "secondary.hover.background",
            format_hex_rgb(secondary_hover),
        ),
        (
            "secondary.active.background",
            format_hex_rgb(secondary_active),
        ),
        ("muted.background", format_hex_rgb(muted_bg)),
        ("muted.foreground", format_hex_rgb(muted_fg)),
        ("panel.background", format_hex_rgb(panel_bg)),
        ("popover.background", format_hex_rgb(popover_bg)),
        ("popover.foreground", format_hex_rgb(fg_safe)),
        ("sidebar.background", format_hex_rgb(chrome_bg)),
        ("sidebar.foreground", format_hex_rgb(sidebar_fg)),
        ("sidebar.border", format_hex_rgb(border_rgb)),
        (
            "sidebar.accent.background",
            format_hex_rgb(sidebar_accent_bg),
        ),
        (
            "sidebar.accent.foreground",
            format_hex_rgb(sidebar_accent_fg),
        ),
        ("title_bar.background", format_hex_rgb(chrome_bg)),
        ("status_bar.background", format_hex_rgb(chrome_bg)),
        ("link", format_hex_rgb(link_rgb)),
    ];
    for (k, v) in entries {
        map.insert(k.to_string(), v);
    }
    map
}

fn apply_desktop_overrides(colors: &mut BTreeMap<String, String>, cfg: &DesktopPackConfig) {
    if let Some(buttons) = &cfg.buttons {
        insert_opt(colors, "primary.background", &buttons.primary_background);
        insert_opt(colors, "primary.foreground", &buttons.primary_foreground);
        insert_opt(
            colors,
            "secondary.background",
            &buttons.secondary_background,
        );
        insert_opt(
            colors,
            "secondary.foreground",
            &buttons.secondary_foreground,
        );
    }
    if let Some(surfaces) = &cfg.surfaces {
        insert_opt(colors, "panel.background", &surfaces.panel);
        insert_opt(colors, "popover.background", &surfaces.popover);
        insert_opt(colors, "muted.background", &surfaces.muted);
        insert_opt(colors, "border", &surfaces.border);
    }
    if let Some(sidebar) = &cfg.sidebar {
        insert_opt(colors, "sidebar.background", &sidebar.background);
        insert_opt(colors, "sidebar.foreground", &sidebar.foreground);
        insert_opt(colors, "sidebar.border", &sidebar.border);
    }
    if let Some(card) = &cfg.card {
        insert_opt(colors, "window.border", &card.border);
    }
    for (k, v) in &cfg.colors {
        colors.insert(k.clone(), v.clone());
    }
}

fn insert_opt(map: &mut BTreeMap<String, String>, key: &str, val: &Option<String>) {
    if let Some(v) = val {
        map.insert(key.to_string(), v.clone());
    }
}

fn enforce_palette_contrast(
    colors: &mut BTreeMap<String, String>,
    min_text: f64,
    min_ui: f64,
) -> Result<()> {
    let text_pairs: [(&str, &str); 9] = [
        ("foreground", "background"),
        ("foreground", "panel.background"),
        ("muted.foreground", "muted.background"),
        ("primary.foreground", "primary.background"),
        ("secondary.foreground", "secondary.background"),
        ("popover.foreground", "popover.background"),
        ("accent.foreground", "accent.background"),
        ("sidebar.foreground", "sidebar.background"),
        ("sidebar.accent.foreground", "sidebar.accent.background"),
    ];
    for (fg_key, bg_key) in text_pairs {
        clamp_pair(colors, fg_key, bg_key, min_text)?;
    }

    let ui_pairs: [(&str, &str); 3] = [
        ("primary.background", "background"),
        ("ring", "background"),
        ("link", "background"),
    ];
    for (fg_key, bg_key) in ui_pairs {
        clamp_pair(colors, fg_key, bg_key, min_ui)?;
    }
    // Re-check primary.foreground after primary.background may have shifted.
    clamp_pair(colors, "primary.foreground", "primary.background", min_text)?;
    Ok(())
}

fn max_achievable_text_contrast(bg: Rgb) -> f64 {
    let on_white = crate::contrast::contrast_ratio((255, 255, 255), bg);
    let on_black = crate::contrast::contrast_ratio((0, 0, 0), bg);
    on_white.max(on_black)
}

/// Shift a surface color away from the mid-luminance dead zone when neither pure
/// black nor pure white text can achieve `min_text` contrast against it.
fn ensure_achievable_bg_for_text(bg: Rgb, prefer_darken: bool, min_text: f64) -> Rgb {
    if max_achievable_text_contrast(bg) >= min_text {
        return bg;
    }
    let target = if prefer_darken {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best = target;
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        let cand = mix_rgb(bg, target, mid);
        if max_achievable_text_contrast(cand) >= min_text {
            best = cand;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

fn clamp_pair(
    colors: &mut BTreeMap<String, String>,
    fg_key: &str,
    bg_key: &str,
    min_ratio: f64,
) -> Result<()> {
    let (Some(fg_hex), Some(bg_hex)) = (colors.get(fg_key).cloned(), colors.get(bg_key).cloned())
    else {
        return Ok(());
    };
    let fg = parse_hex_rgba(&fg_hex)?;
    let bg = parse_hex_rgba(&bg_hex)?;
    if effective_contrast_ratio(fg, bg) < min_ratio {
        let fixed = adjust_rgba_for_contrast(fg, bg, min_ratio);
        colors.insert(fg_key.to_string(), format_hex_rgba(fixed));
    }
    Ok(())
}

fn resolve_geometry(desktop: Option<&DesktopPackConfig>) -> (f32, f32, f32, f32) {
    let geo = desktop.and_then(|d| d.geometry.as_ref());
    let layout = desktop.and_then(|d| d.layout.as_ref());
    let radius_scale = layout.and_then(|l| l.corner_radius_scale).unwrap_or(1.0);
    let radius = geo
        .and_then(|g| g.radius)
        .unwrap_or(10.0 * radius_scale)
        .clamp(0.0, 24.0);
    let radius_lg = geo
        .and_then(|g| g.radius_lg)
        .unwrap_or(14.0 * radius_scale)
        .clamp(0.0, 32.0);
    let border_width = geo
        .and_then(|g| g.border_width)
        .unwrap_or(1.0)
        .clamp(0.5, 4.0);
    let typo = geo
        .and_then(|g| g.typography_scale)
        .or_else(|| layout.and_then(|l| l.typography_scale))
        .unwrap_or(1.0)
        .clamp(0.8, 1.4);
    (radius, radius_lg, border_width, typo)
}

fn resolve_glass(desktop: Option<&DesktopPackConfig>, is_dark: bool) -> (f32, f32) {
    let glass = desktop.and_then(|d| d.glass.as_ref());
    let opacity = glass
        .and_then(|g| g.opacity)
        .unwrap_or(if is_dark { 0.88 } else { 0.92 })
        .clamp(0.3, 1.0);
    let blur_px = glass
        .and_then(|g| g.blur_px)
        .unwrap_or(12.0)
        .clamp(0.0, 48.0);
    (opacity, blur_px)
}

fn resolve_hero(desktop: Option<&DesktopPackConfig>) -> (Option<String>, f32, f32) {
    let hero = desktop.and_then(|d| d.hero.as_ref());
    let backdrop = hero
        .and_then(|h| h.backdrop.clone())
        .or_else(|| desktop.and_then(|d| d.layout.as_ref().and_then(|l| l.hero_backdrop.clone())));
    let dim = hero.and_then(|h| h.dim).unwrap_or(0.45).clamp(0.0, 0.95);
    let blur_px = hero
        .and_then(|h| h.blur_px)
        .unwrap_or(16.0)
        .clamp(0.0, 64.0);
    (backdrop, dim, blur_px)
}

fn resolve_card(
    desktop: Option<&DesktopPackConfig>,
    default_radius: f32,
) -> (Option<String>, f32, f32) {
    let card = desktop.and_then(|d| d.card.as_ref());
    let density = card
        .and_then(|c| c.density.clone())
        .or_else(|| desktop.and_then(|d| d.layout.as_ref().and_then(|l| l.card_density.clone())));
    let radius = card
        .and_then(|c| c.radius)
        .unwrap_or(default_radius)
        .clamp(0.0, 24.0);
    let hover_lift = card
        .and_then(|c| c.hover_lift)
        .unwrap_or(2.0)
        .clamp(0.0, 12.0);
    (density, radius, hover_lift)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ember_seed() -> ThemeSeed {
        ThemeSeed {
            mode: ThemeModePref::Dark,
            background: "#121016".to_string(),
            surface: "#1c1824".to_string(),
            foreground: "#f3effa".to_string(),
            accent: "#ff6b2c".to_string(),
            highlight: Some("#ff8e53".to_string()),
        }
    }

    #[test]
    fn derives_distinct_palettes_across_all_four_coloring_modes() {
        let seed = ember_seed();
        let mut results = Vec::new();
        for mode in [
            ColoringMode::NeutralChrome,
            ColoringMode::TintedChrome,
            ColoringMode::AccentOnChrome,
            ColoringMode::TintedSurfaces,
        ] {
            let controls = DerivationControls {
                coloring_mode: mode,
                ..DerivationControls::default()
            };
            let derived = vivaldi_derive(&seed, &controls, None, None, None).unwrap();
            assert!(derived.is_dark);
            assert_eq!(derived.coloring_mode, mode);
            // Verify WCAG text contrast on sidebar and primary buttons for every mode.
            let sb_fg = parse_hex_rgba(&derived.colors["sidebar.foreground"]).unwrap();
            let sb_bg = parse_hex_rgba(&derived.colors["sidebar.background"]).unwrap();
            assert!(
                effective_contrast_ratio(sb_fg, sb_bg) >= WCAG_TEXT_MIN,
                "sidebar contrast failed for {mode:?}"
            );
            let p_fg = parse_hex_rgba(&derived.colors["primary.foreground"]).unwrap();
            let p_bg = parse_hex_rgba(&derived.colors["primary.background"]).unwrap();
            assert!(
                effective_contrast_ratio(p_fg, p_bg) >= WCAG_TEXT_MIN,
                "primary contrast failed for {mode:?}"
            );
            results.push(derived);
        }

        // NeutralChrome, TintedChrome, AccentOnChrome all produce distinct sidebar backgrounds.
        assert_ne!(
            results[0].colors["sidebar.background"],
            results[1].colors["sidebar.background"]
        );
        assert_ne!(
            results[1].colors["sidebar.background"],
            results[2].colors["sidebar.background"]
        );
        // TintedSurfaces tints panel.background relative to NeutralChrome.
        assert_ne!(
            results[0].colors["panel.background"],
            results[3].colors["panel.background"]
        );
    }

    #[test]
    fn contrast_boost_and_alpha_override_enforce_wcag() {
        let seed = ember_seed();
        let controls = DerivationControls {
            contrast_boost: 1.0,
            ..DerivationControls::default()
        };
        let mut overrides = DesktopPackConfig::default();
        // Inject near-invisible #FFFFFF02 foreground override over #121016 background.
        overrides
            .colors
            .insert("foreground".to_string(), "#ffffff02".to_string());

        let derived = vivaldi_derive(&seed, &controls, Some(&overrides), None, None).unwrap();
        assert!((derived.min_text_contrast - WCAG_ENHANCED_TEXT_MIN).abs() < 1e-6);

        let fg = parse_hex_rgba(&derived.colors["foreground"]).unwrap();
        let bg = parse_hex_rgba(&derived.colors["background"]).unwrap();
        assert!(
            effective_contrast_ratio(fg, bg) >= WCAG_ENHANCED_TEXT_MIN,
            "expected >= 7.0:1 after alpha-aware clamp, got {:.2}",
            effective_contrast_ratio(fg, bg)
        );
    }

    #[test]
    fn prioritize_system_scheme_and_game_art_accent_with_saturation_cap() {
        let seed = ember_seed();
        let controls = DerivationControls {
            prioritize_system_scheme: true,
            accent_from_game_art: true,
            accent_saturation_cap: Some(0.35),
            ..DerivationControls::default()
        };
        let derived = vivaldi_derive(&seed, &controls, None, Some(false), Some("#00ff00")).unwrap();
        assert!(!derived.is_dark);
        let accent_rgb = parse_hex_rgb(&derived.effective_accent).unwrap();
        let (_, sat, _) = rgb_to_hsl(accent_rgb);
        // Saturation cap reduced neon green (#00ff00, sat 1.0) down near <= 0.35 (with slight WCAG shift allowed).
        assert!(sat < 0.65, "expected capped saturation, got {sat:.2}");
    }
}
