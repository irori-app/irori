//! Thin Desktop ThemeResolver v2 wiring over `irori_packs::vivaldi_derive`.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::{ActiveTheme as _, ThemeConfig, ThemeMode, try_parse_color};
use gpui_kit::{App, Global, Hsla, Rgba, SharedString};
use irori_core_io::archive_guard;
use irori_packs::{
    DerivedDesktopTheme, DiscoveredAssets, PacksService, ThemeModePref, WallpaperSpec,
    parse_hex_rgba, vivaldi_derive,
};
use irori_settings_schema::{LibraryBackground, LibraryBackgroundBlur, UiPrefs};

use crate::components::strongest_legible_weight;

use crate::style::ActionAccent;
use irori_packs::composition::{IconOverlayStore, PackComposition};
pub use irori_packs::{
    composition::LoadedDesktopPack, drawer, layout::DesktopLayout, regions, scenes,
};
pub mod cards;
pub mod fonts;
pub mod library;
pub mod media;
pub mod scene;
pub mod studio_art;
pub use media::PreparedPack;

pub fn load_desktop_assets(
    view: &PackComposition<'_>,
) -> (Option<PreparedPack>, Option<IconOverlayStore>) {
    let (pack, icons) = view.desktop_assets(load_pack_icons);
    let prepared = pack.map(|p| {
        let options = view.resolved_options_for(&p);
        let mut prepared = media::prepare(p, false);
        prepared.options = options;
        prepared
    });
    (prepared, icons)
}

pub fn load_pack_icons(root: &Path, assets: &DiscoveredAssets) -> IconOverlayStore {
    use crate::components::StoreLogo;
    IconOverlayStore::load(root, assets, |id| {
        StoreLogo::from_asset_id(id).map(StoreLogo::asset_id)
    })
}

/// Resolved desktop backdrop respecting `strongest_legible_weight` legibility caps.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResolvedDesktopBackdrop {
    Solid {
        color: Hsla,
    },
    Gradient {
        stops: Vec<Hsla>,
        angle: u16,
        weight: f32,
    },
    Image {
        path: PathBuf,
        fit: Option<String>,
        blur_px: f32,
        weight: f32,
        dim: f32,
    },
    GameArt {
        blur_px: f32,
        dim: f32,
    },
}

/// Inputs for pure desktop backdrop resolution.
pub(crate) struct BackdropInputs<'a> {
    pub bg: Hsla,
    pub inks: &'a [Hsla],
    pub image_tones: Option<[[u8; 3]; 2]>,
    pub prefs: &'a UiPrefs,
    pub reduce_transparency: bool,
}

/// Pure resolved output for a desktop pack in both light and dark variants.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedDesktopPack {
    pub light: ThemeConfig,
    pub dark: ThemeConfig,
    pub preferred_dark: Option<bool>,
    #[cfg(test)]
    pub derived: DerivedDesktopTheme,
    pub backdrop: ResolvedDesktopBackdrop,
}

struct ActivePackState {
    layout: DesktopLayout,
    pack: Option<PreparedPack>,
    backdrop: Option<ResolvedDesktopBackdrop>,
    revision: u64,
}

impl Global for ActivePackState {}

/// Stage an in-memory palette or layout. Use prepare on a loading worker
/// for packs with static media.
pub fn stage_active_pack(pack: Option<LoadedDesktopPack>, cx: &mut App) {
    stage_prepared_pack(pack.map(PreparedPack::palette), cx);
}

#[cfg(test)]
pub(crate) fn set_active_pack(pack: Option<LoadedDesktopPack>, cx: &mut App) {
    set_prepared_pack(pack.map(PreparedPack::palette), cx);
}

pub fn stage_prepared_pack(pack: Option<PreparedPack>, cx: &mut App) {
    let revision = cx.try_global::<ActivePackState>().map_or(0, |s| s.revision) + 1;
    let layout = pack
        .as_ref()
        .and_then(|p| p.manifest.desktop.as_ref())
        .map(DesktopLayout::from_config)
        .unwrap_or_default();
    fonts::apply(pack.as_ref(), false, cx);
    scene::clear_dashboard_cache();
    cx.set_global(ActivePackState {
        layout,
        pack,
        backdrop: None,
        revision,
    });
}

pub fn set_prepared_pack(pack: Option<PreparedPack>, cx: &mut App) {
    stage_prepared_pack(pack, cx);
    if crate::state::try_backend(cx).is_some() {
        crate::theme::reapply(cx);
    }
}

pub(crate) fn clear_backdrop(cx: &mut App) {
    if cx.has_global::<ActivePackState>() {
        cx.global_mut::<ActivePackState>().backdrop = None;
    }
}

pub fn active_pack_revision(cx: &App) -> u64 {
    cx.try_global::<ActivePackState>()
        .filter(|s| s.pack.is_some())
        .map_or(0, |s| s.revision)
}

/// Monotonic revision bumped on every pack change (including clearing to default).
pub(crate) fn pack_revision(cx: &App) -> u64 {
    cx.try_global::<ActivePackState>().map_or(0, |s| s.revision)
}

/// Typed hints work for layout-only packs without a palette. Do not
/// expose stale hints between a settings edit and its worker completion.
pub fn requested_layout(prefs: &UiPrefs, cx: &App) -> DesktopLayout {
    media::selected(prefs, cx)
        .map(|_| cx.global::<ActivePackState>().layout)
        .unwrap_or_default()
}

/// Resolve the opt-in before requesting any artwork. The ordinary theme
/// remains authoritative while the worker decodes the first image.
pub fn game_accent(prefs: &UiPrefs, cx: &App) -> Option<ActionAccent> {
    let pack = media::selected(prefs, cx)?;
    let controls = pack.manifest.effective_desktop_controls()?;
    if !controls.accent_from_game_art
        || prefs.accent_rgb().is_some()
        || crate::theme::system_contrast(cx)
        || crate::state::try_backend(cx).is_some_and(|b| b.ext_host.is_suppressed())
        || cx
            .try_global::<crate::appearance::Override>()
            .is_some_and(|o| o.appearance.chooses_primary(cx.theme().mode.is_dark()))
        || pack.manifest.desktop.as_ref().is_some_and(|d| {
            d.buttons
                .as_ref()
                .is_some_and(|b| b.primary_background.is_some() || b.primary_foreground.is_some())
                || d.colors.keys().any(|key| key.starts_with("primary."))
        })
    {
        return None;
    }
    Some(ActionAccent::new(
        cx.theme().background,
        controls.accent_saturation_cap,
        controls.contrast_boost,
    ))
}

pub fn active_layout(prefs: &UiPrefs, cx: &App) -> DesktopLayout {
    requested_layout(prefs, cx).permitted(prefs.pack_layout)
}

pub fn card_density(prefs: &UiPrefs, cx: &App) -> irori_settings_schema::settings::Density {
    active_layout(prefs, cx).density.unwrap_or(prefs.density)
}

/// Final cover geometry shared by the grid and both live previews.
/// Explicit outline-only hover and reduced motion always win.
pub fn cover_geometry(prefs: &UiPrefs, cx: &App) -> (gpui_kit::Pixels, f32) {
    let layout = active_layout(prefs, cx);
    let radius = layout
        .radius
        .map(gpui_kit::px)
        .unwrap_or_else(|| crate::components::cover_radius(prefs.cover_corners, cx));
    let lift = if prefs.cover_hover == irori_settings_schema::settings::CoverHover::Lift
        && !prefs.reduce_motion
        && !cx.reduce_motion()
    {
        layout.lift.unwrap_or(3.)
    } else {
        0.
    };
    (radius, lift)
}

#[cfg(test)]
pub(crate) fn active_backdrop(cx: &App) -> Option<ResolvedDesktopBackdrop> {
    cx.try_global::<ActivePackState>()
        .and_then(|s| s.backdrop.clone())
}

/// Load an installed pack matching `pack_id` from `packs_root` via `PacksService`.
pub fn load_installed_pack(packs_root: &Path, pack_id: &str) -> Option<LoadedDesktopPack> {
    PacksService::new(packs_root.to_path_buf())
        .get_installed(pack_id)
        .map(load_pack_assets)
}

/// Discover assets only after a slot has selected this pack. Does disk I/O.
pub(crate) fn load_pack_assets(installed: irori_packs::InstalledPack) -> LoadedDesktopPack {
    let discovered = DiscoveredAssets::discover_dir(&installed.dir).unwrap_or_default();
    LoadedDesktopPack {
        dir: installed.dir,
        manifest: installed.manifest,
        discovered,
        parts: None,
        is_dev: false,
    }
}

fn apply_derived_to_config(
    base: &ThemeConfig,
    pack_id: &str,
    derived: &DerivedDesktopTheme,
) -> ThemeConfig {
    let Ok(serde_json::Value::Object(mut colors)) = serde_json::to_value(&base.colors) else {
        return base.clone();
    };
    for (key, value) in &derived.colors {
        colors.insert(key.clone(), value.clone().into());
    }
    match serde_json::from_value(serde_json::Value::Object(colors)) {
        Ok(colors) => {
            let mut cfg = base.clone();
            cfg.colors = colors;
            cfg.radius = Some(derived.radius.round() as usize);
            cfg.radius_lg = Some(derived.radius_lg.round() as usize);
            cfg.name = SharedString::from(format!("pack:{pack_id}"));
            cfg.mode = if derived.is_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            cfg
        }
        Err(e) => {
            tracing::warn!("applying derived pack `{pack_id}` to ThemeConfig failed: {e}");
            base.clone()
        }
    }
}

fn rgb_luma(c: [u8; 3]) -> u32 {
    299 * u32::from(c[0]) + 587 * u32::from(c[1]) + 114 * u32::from(c[2])
}

fn default_blur_px(blur: LibraryBackgroundBlur) -> f32 {
    match blur {
        LibraryBackgroundBlur::Sharp => 0.0,
        LibraryBackgroundBlur::Standard => 16.0,
        LibraryBackgroundBlur::Soft => 32.0,
    }
}

/// Resolve the active desktop pack's backdrop while enforcing `strongest_legible_weight`.
pub(crate) fn resolve_desktop_backdrop(
    pack: &LoadedDesktopPack,
    input: &BackdropInputs<'_>,
) -> ResolvedDesktopBackdrop {
    if input.reduce_transparency {
        return ResolvedDesktopBackdrop::Solid { color: input.bg };
    }
    if input.prefs.library_background == LibraryBackground::Picture
        && !input.prefs.library_background_picture.trim().is_empty()
    {
        let tones = input.image_tones.unwrap_or([[0, 0, 0], [255, 255, 255]]);
        let strength = input.prefs.library_background_strength.min(100) as f32 / 100.0;
        let dim = input.prefs.library_background_dim.min(100) as f32 / 100.0;
        let weight = strongest_legible_weight(input.bg, input.inks, tones, strength) * (1.0 - dim);
        return ResolvedDesktopBackdrop::Image {
            path: PathBuf::from(input.prefs.library_background_picture.trim()),
            fit: None,
            blur_px: default_blur_px(input.prefs.library_background_blur),
            weight,
            dim,
        };
    }
    let Some(pack) = pack.background_source(false) else {
        return ResolvedDesktopBackdrop::Solid { color: input.bg };
    };
    match pack.wallpaper(false).as_deref() {
        None => ResolvedDesktopBackdrop::Solid { color: input.bg },
        Some(WallpaperSpec::Solid { color }) => ResolvedDesktopBackdrop::Solid {
            color: color
                .as_deref()
                .and_then(|s| try_parse_color(s).ok())
                .unwrap_or(input.bg),
        },
        Some(WallpaperSpec::Gradient { stops, angle }) => {
            let parsed: Vec<(Hsla, [u8; 3])> = stops
                .iter()
                .filter_map(|s| {
                    let (r, g, b, _) = parse_hex_rgba(s).ok()?;
                    let hsla = Rgba {
                        r: f32::from(r) / 255.0,
                        g: f32::from(g) / 255.0,
                        b: f32::from(b) / 255.0,
                        a: 1.0,
                    }
                    .into();
                    Some((hsla, [r, g, b]))
                })
                .collect();
            if !(2..=8).contains(&parsed.len()) || parsed.len() != stops.len() {
                return ResolvedDesktopBackdrop::Solid { color: input.bg };
            }
            let darkest = parsed
                .iter()
                .min_by_key(|(_, c)| rgb_luma(*c))
                .map_or([0, 0, 0], |x| x.1);
            let lightest = parsed
                .iter()
                .max_by_key(|(_, c)| rgb_luma(*c))
                .map_or([255, 255, 255], |x| x.1);
            let weight = strongest_legible_weight(input.bg, input.inks, [darkest, lightest], 1.0);
            ResolvedDesktopBackdrop::Gradient {
                stops: parsed.into_iter().map(|(c, _)| c).collect(),
                angle: *angle,
                weight,
            }
        }
        Some(WallpaperSpec::Image {
            path,
            fit,
            blur_px,
            opacity,
            dim,
        }) => {
            let Some(rel) = archive_guard::relative_entry_path(Path::new(path)) else {
                return ResolvedDesktopBackdrop::Solid { color: input.bg };
            };
            let tones = input.image_tones.unwrap_or([[0, 0, 0], [255, 255, 255]]);
            let max_w = opacity.unwrap_or(1.0).clamp(0.0, 1.0);
            let dim_v = dim.unwrap_or(0.0).clamp(0.0, 0.95);
            let weight =
                strongest_legible_weight(input.bg, input.inks, tones, max_w) * (1.0 - dim_v);
            ResolvedDesktopBackdrop::Image {
                path: pack.dir.join(rel),
                fit: fit.clone(),
                blur_px: blur_px.unwrap_or(16.0).clamp(0.0, 64.0),
                weight,
                dim: dim_v,
            }
        }
        Some(WallpaperSpec::GameArt { blur_px, dim }) => ResolvedDesktopBackdrop::GameArt {
            blur_px: blur_px
                .unwrap_or_else(|| default_blur_px(input.prefs.library_background_blur))
                .clamp(0.0, 64.0),
            dim: dim.unwrap_or(0.45).clamp(0.0, 0.95),
        },
    }
}

/// Resolve a loaded desktop pack via `vivaldi_derive` into light/dark `ThemeConfig`s and backdrop.
pub(crate) fn resolve_desktop_pack(
    pack: &LoadedDesktopPack,
    prefs: &UiPrefs,
    base_light: &ThemeConfig,
    base_dark: &ThemeConfig,
    system_dark: bool,
    reduce_transparency: bool,
) -> Result<Option<ResolvedDesktopPack>> {
    let Some(seed) = pack.manifest.seed.as_ref() else {
        return Ok(None);
    };
    let controls = pack
        .manifest
        .effective_desktop_controls()
        .cloned()
        .unwrap_or_default();
    let desktop = pack.manifest.desktop.as_ref();
    let derived = vivaldi_derive(seed, &controls, desktop, Some(system_dark), None)?;
    let preferred_dark = (!controls.prioritize_system_scheme && seed.mode != ThemeModePref::Auto)
        .then_some(derived.is_dark);
    let color = |key: &str| {
        derived
            .colors
            .get(key)
            .and_then(|s| try_parse_color(s).ok())
    };
    let bg = color("background").unwrap_or_else(gpui_kit::black);
    let fg = color("foreground").unwrap_or_else(gpui_kit::white);
    let muted = color("muted.foreground").unwrap_or(fg);
    let backdrop = resolve_desktop_backdrop(
        pack,
        &BackdropInputs {
            bg,
            inks: &[fg, muted],
            image_tones: None,
            prefs,
            reduce_transparency,
        },
    );
    // The resolved palette already supplies one half of the pair.
    let mut forced = controls;
    forced.prioritize_system_scheme = true;
    let other = vivaldi_derive(seed, &forced, desktop, Some(!derived.is_dark), None)?;
    let (light, dark) = if derived.is_dark {
        (&other, &derived)
    } else {
        (&derived, &other)
    };
    Ok(Some(ResolvedDesktopPack {
        light: apply_derived_to_config(base_light, &pack.manifest.id, light),
        dark: apply_derived_to_config(base_dark, &pack.manifest.id, dark),
        preferred_dark,
        #[cfg(test)]
        derived,
        backdrop,
    }))
}

pub(crate) struct ActivePackPair {
    pub(crate) light: Rc<ThemeConfig>,
    pub(crate) dark: Rc<ThemeConfig>,
    pub(crate) preferred_dark: Option<bool>,
}

pub(crate) fn pair_for(
    prefs: &UiPrefs,
    base_light: Option<Rc<ThemeConfig>>,
    base_dark: Option<Rc<ThemeConfig>>,
    system_dark: bool,
    reduce_transparency: bool,
    cx: &mut App,
) -> Option<ActivePackPair> {
    let Some(pack) = media::selected(prefs, cx) else {
        clear_backdrop(cx);
        return None;
    };
    let resolved = match resolve_desktop_pack(
        pack,
        prefs,
        base_light.as_deref()?,
        base_dark.as_deref()?,
        system_dark,
        reduce_transparency,
    ) {
        Ok(Some(r)) => r,
        Ok(None) => return None,
        Err(e) => {
            tracing::warn!(
                "resolving desktop pack `{}` failed: {e:#}",
                pack.manifest.id
            );
            return None;
        }
    };
    cx.global_mut::<ActivePackState>().backdrop = Some(resolved.backdrop);
    Some(ActivePackPair {
        light: Rc::new(resolved.light),
        dark: Rc::new(resolved.dark),
        preferred_dark: resolved.preferred_dark,
    })
}

#[cfg(test)]
#[path = "pack_theme_tests.rs"]
mod tests;

use gpui_kit::assets::IconName as I;
use scenes::NavLink;
/// One visual identity for the live desktop and the theme editor.
pub fn navigation_link(link: NavLink) -> (&'static str, I) {
    match link {
        NavLink::Search => ("shell.search.placeholder", I::Search),
        NavLink::Library => ("shell.nav.library", I::LibraryBig),
        NavLink::Downloads => ("shell.nav.downloads", I::Download),
        NavLink::Stores => ("shell.nav.stores", I::Store),
        NavLink::Stats => ("shell.nav.stats", I::ChartColumn),
        NavLink::Settings => ("shell.nav.settings", I::Settings),
    }
}
