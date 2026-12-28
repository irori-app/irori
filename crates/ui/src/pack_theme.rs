//! Thin Desktop ThemeResolver v2 wiring over `irori_packs::vivaldi_derive`.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::{ThemeConfig, ThemeMode, try_parse_color};
use gpui_kit::{App, Global, Hsla, Rgba, SharedString};
use irori_core_io::archive_guard;
use irori_packs::{
    DerivedDesktopTheme, DiscoveredAssets, PackManifest, PacksService, ThemeModePref,
    WallpaperSpec, parse_hex_rgba, vivaldi_derive,
};
use irori_settings_schema::{LibraryBackground, LibraryBackgroundBlur, UiPrefs};

use crate::components::strongest_legible_weight;

/// Loaded desktop pack manifest and folder-convention assets ready for resolution.
#[derive(Debug, Clone)]
pub struct LoadedDesktopPack {
    pub dir: PathBuf,
    pub manifest: PackManifest,
    pub discovered: DiscoveredAssets,
    pub is_dev: bool,
}

/// Resolved desktop backdrop respecting `strongest_legible_weight` legibility caps.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedDesktopBackdrop {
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
pub struct BackdropInputs<'a> {
    pub bg: Hsla,
    pub inks: &'a [Hsla],
    pub image_tones: Option<[[u8; 3]; 2]>,
    pub prefs: &'a UiPrefs,
    pub reduce_transparency: bool,
}

/// Pure resolved output for a desktop pack in both light and dark variants.
#[derive(Debug, Clone)]
pub struct ResolvedDesktopPack {
    pub pack_id: String,
    pub light: ThemeConfig,
    pub dark: ThemeConfig,
    pub preferred_dark: Option<bool>,
    pub derived: DerivedDesktopTheme,
    pub backdrop: ResolvedDesktopBackdrop,
}

struct ActivePackState {
    pack: Option<LoadedDesktopPack>,
    backdrop: Option<ResolvedDesktopBackdrop>,
    revision: u64,
}

impl Global for ActivePackState {}

pub fn set_active_pack(pack: Option<LoadedDesktopPack>, cx: &mut App) {
    let revision = cx.try_global::<ActivePackState>().map_or(0, |s| s.revision) + 1;
    cx.set_global(ActivePackState {
        pack,
        backdrop: None,
        revision,
    });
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

pub fn active_backdrop(cx: &App) -> Option<ResolvedDesktopBackdrop> {
    cx.try_global::<ActivePackState>()
        .and_then(|s| s.backdrop.clone())
}

/// Load an installed pack matching `pack_id` from `packs_root` via `PacksService`.
pub fn load_installed_pack(packs_root: &Path, pack_id: &str) -> Option<LoadedDesktopPack> {
    let installed = PacksService::new(packs_root.to_path_buf())
        .list_installed()
        .into_iter()
        .find(|p| p.manifest.id == pack_id)?;
    let discovered = DiscoveredAssets::discover_dir(&installed.dir).unwrap_or_default();
    Some(LoadedDesktopPack {
        dir: installed.dir,
        manifest: installed.manifest,
        discovered,
        is_dev: false,
    })
}

fn apply_derived_to_config(
    base: &ThemeConfig,
    pack_id: &str,
    derived: &DerivedDesktopTheme,
) -> ThemeConfig {
    let Ok(mut doc) = serde_json::to_value(base) else {
        return base.clone();
    };
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("name".into(), serde_json::json!(format!("pack:{pack_id}")));
        obj.insert(
            "mode".into(),
            serde_json::json!(if derived.is_dark { "dark" } else { "light" }),
        );
        obj.insert(
            "radius".into(),
            serde_json::json!(derived.radius.round() as u32),
        );
        obj.insert(
            "radius_lg".into(),
            serde_json::json!(derived.radius_lg.round() as u32),
        );
        if let Some(colors) = obj.get_mut("colors").and_then(|v| v.as_object_mut()) {
            for (k, v) in &derived.colors {
                colors.insert(k.clone(), serde_json::Value::String(v.clone()));
            }
        }
    }
    match serde_json::from_value::<ThemeConfig>(doc) {
        Ok(mut cfg) => {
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
pub fn resolve_desktop_backdrop(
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
    let discovered_img = pack
        .discovered
        .wallpaper
        .as_ref()
        .map(|rel| WallpaperSpec::Image {
            path: rel.to_string_lossy().into_owned(),
            fit: None,
            blur_px: None,
            opacity: None,
            dim: None,
        });
    let spec = pack
        .manifest
        .desktop
        .as_ref()
        .and_then(|d| d.wallpaper.as_ref())
        .or(discovered_img.as_ref());
    match spec {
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
pub fn resolve_desktop_pack(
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
    let derived = vivaldi_derive(
        seed,
        &controls,
        pack.manifest.desktop.as_ref(),
        Some(system_dark),
        None,
    )?;
    let mut forced = controls.clone();
    forced.prioritize_system_scheme = true;
    let derived_light = vivaldi_derive(
        seed,
        &forced,
        pack.manifest.desktop.as_ref(),
        Some(false),
        None,
    )?;
    let derived_dark = vivaldi_derive(
        seed,
        &forced,
        pack.manifest.desktop.as_ref(),
        Some(true),
        None,
    )?;
    let preferred_dark = (!controls.prioritize_system_scheme && seed.mode != ThemeModePref::Auto)
        .then_some(derived.is_dark);
    let bg = derived
        .colors
        .get("background")
        .and_then(|s| try_parse_color(s).ok())
        .unwrap_or_else(gpui_kit::black);
    let fg = derived
        .colors
        .get("foreground")
        .and_then(|s| try_parse_color(s).ok())
        .unwrap_or_else(gpui_kit::white);
    let muted = derived
        .colors
        .get("muted.foreground")
        .and_then(|s| try_parse_color(s).ok())
        .unwrap_or(fg);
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
    Ok(Some(ResolvedDesktopPack {
        pack_id: pack.manifest.id.clone(),
        light: apply_derived_to_config(base_light, &pack.manifest.id, &derived_light),
        dark: apply_derived_to_config(base_dark, &pack.manifest.id, &derived_dark),
        preferred_dark,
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
    let pack = cx
        .try_global::<ActivePackState>()
        .and_then(|s| s.pack.clone())?;
    if !pack.is_dev && prefs.pack_slots.effective_desktop_pack() != Some(pack.manifest.id.as_str())
    {
        clear_backdrop(cx);
        return None;
    }
    let resolved = match resolve_desktop_pack(
        &pack,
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
    if cx.has_global::<ActivePackState>() {
        cx.global_mut::<ActivePackState>().backdrop = Some(resolved.backdrop);
    }
    Some(ActivePackPair {
        light: Rc::new(resolved.light),
        dark: Rc::new(resolved.dark),
        preferred_dark: resolved.preferred_dark,
    })
}

#[cfg(test)]
#[path = "pack_theme_tests.rs"]
mod tests;
