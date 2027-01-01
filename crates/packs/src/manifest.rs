//! `PackManifest` v2 (with v1 compatibility), canonical `ThemeSeed`,
//! `DerivationControls`, `ValidationProfile`, and ergonomic local-draft defaults.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contrast::{is_dark_rgb, parse_hex_rgb};
use crate::discovery::DiscoveredAssets;
use crate::l10n::{LocalizedEntry, resolve_localized};

/// Pack manifest v1 schema version (backward compatibility).
pub const PACK_MANIFEST_VERSION_V1: u32 = 1;
/// Pack manifest v2 schema version (canonical unified ThemeSeed format).
pub const PACK_MANIFEST_VERSION_V2: u32 = 2;
/// Maximum `manifest.json` size (256 KiB).
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Default version assigned to local draft packs when `version` is omitted.
pub const LOCAL_DEFAULT_VERSION: &str = "0.0.0-local";
/// Canonical v2 schema ID. Starters link to a sibling copy for offline editors.
pub const PACK_SCHEMA_URL: &str = "https://addons.irori.app/schemas/pack-v2.schema.json";

/// Strictness profile used when parsing and validating a pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationProfile {
    /// Local folder / `--pack-dev` authoring mode: `id` defaults to
    /// `local.<slug(dir_or_name)>`, `version` defaults to `"0.0.0-local"`,
    /// and `targets` are auto-inferred from blocks and discovered folders.
    LocalDraft,
    /// Packaged `.irori-pack.zip` and community Hub submission mode: requires
    /// reverse-DNS `id` (not `local.*`), explicit `version`, and `manifest.id == dir_name`
    /// when installed.
    HubStrict,
}

/// Target surface affected by a declarative pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackTarget {
    Desktop,
    Bigpicture,
}

/// Preferred color mode of a [`ThemeSeed`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeModePref {
    #[default]
    Auto,
    Dark,
    Light,
}

/// Canonical 4-to-5 color theme seed shared across Desktop, Big Picture,
/// minimal 10-line manifests, and catalog Quick Peek.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeSeed {
    #[serde(default)]
    pub mode: ThemeModePref,
    pub background: String,
    pub surface: String,
    pub foreground: String,
    pub accent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
}

impl ThemeSeed {
    /// Highlight color, defaulting to `accent` when omitted.
    pub fn effective_highlight(&self) -> &str {
        self.highlight.as_deref().unwrap_or(&self.accent)
    }

    /// Resolve whether the seed targets a dark scheme, detecting from
    /// `background` luminance when `mode == ThemeModePref::Auto`.
    pub fn resolved_is_dark(&self) -> Result<bool> {
        match self.mode {
            ThemeModePref::Dark => Ok(true),
            ThemeModePref::Light => Ok(false),
            ThemeModePref::Auto => {
                let bg = parse_hex_rgb(&self.background)?;
                Ok(is_dark_rgb(bg))
            }
        }
    }
}

/// How strongly the accent color tints chrome and surfaces in `vivaldi_derive`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColoringMode {
    #[default]
    NeutralChrome,
    TintedChrome,
    AccentOnChrome,
    TintedSurfaces,
}

/// Vivaldi-inspired derivation controls shared by desktop and Big Picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DerivationControls {
    pub prioritize_system_scheme: bool,
    pub coloring_mode: ColoringMode,
    pub accent_from_game_art: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent_saturation_cap: Option<f32>,
    /// Extra contrast boost in `0.0..=1.0` raising WCAG minimums toward AAA (7:1).
    pub contrast_boost: f32,
}

impl Default for DerivationControls {
    fn default() -> Self {
        Self {
            prioritize_system_scheme: false,
            coloring_mode: ColoringMode::NeutralChrome,
            accent_from_game_art: false,
            accent_saturation_cap: None,
            contrast_boost: 0.0,
        }
    }
}

/// Optional button color overrides in `desktop.buttons`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_foreground: Option<String>,
}

/// Optional surface color overrides in `desktop.surfaces`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub popover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
}

/// Optional corner radius and typography geometry tokens in `desktop.geometry`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeometryOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius_lg: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typography_scale: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Optional translucency / frosted glass tokens in `desktop.glass`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_px: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Optional sidebar styling tokens in `desktop.sidebar`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Optional hero banner styling tokens in `desktop.hero`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeroOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dim: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_px: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Optional game-card styling tokens in `desktop.card`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover_lift: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Declarative wallpaper/background specification (solid, 2..=8 stop gradient,
/// static image, or focused game art).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WallpaperSpec {
    Solid {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    Gradient {
        stops: Vec<String>,
        #[serde(default = "default_gradient_angle")]
        angle: u16,
    },
    Image {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blur_px: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dim: Option<f32>,
    },
    GameArt {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blur_px: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dim: Option<f32>,
    },
}

fn default_gradient_angle() -> u16 {
    180
}

/// Legacy v1 desktop layout section (preserved for full v1 manifest compatibility).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopLayoutConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_density: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero_backdrop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography_scale: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Desktop customization block in `manifest.json` (v1 and v2 compatible).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopPackConfig {
    /// Built-in choice, validated family name or pack-relative font file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// v1 external palette JSON path (e.g. `desktop/palette.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<String>,
    /// v1 layout block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<DesktopLayoutConfig>,
    /// v2 derivation controls overriding top-level `controls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<DerivationControls>,
    /// v2 direct token overrides (e.g. `"primary.background"`, `"sidebar.background"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<ButtonOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaces: Option<SurfaceOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<GeometryOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass: Option<GlassOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<SidebarOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero: Option<HeroOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper: Option<WallpaperSpec>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Big Picture automatic game-art accent mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BpAutoAccent {
    #[default]
    Off,
    AccentOnly,
    AccentAndTint,
    FullVivaldi,
}

/// Big Picture cover presentation options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BpCoverStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expand_focused_cover: Option<bool>,
}

/// Big Picture focus indicator style knobs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BpFocusStyle {
    /// `"ring"`, `"glow"`, or `"both"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width_px: Option<f32>,
}

/// Big Picture customization block in `manifest.json` (v1 and v2 compatible).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BigPicturePackConfig {
    /// Optional independent Big Screen palette. The shared seed remains the fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<ThemeSeed>,
    /// v1 external theme JSON path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carousel_density: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotlight_height: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osk_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_accent: Option<BpAutoAccent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<WallpaperSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covers: Option<BpCoverStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<BpFocusStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shelves: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Explicit asset overrides (optional; folder conventions auto-discover assets).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackAssets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Unified declarative Theme and Layout Pack manifest (`manifest_version` 1 or 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackManifest {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Box<irori_addon_options::Schema>>,
    pub manifest_version: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default)]
    pub targets: Vec<PackTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<ThemeSeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<DerivationControls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<DesktopPackConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bigpicture: Option<BigPicturePackConfig>,
    #[serde(default)]
    pub assets: PackAssets,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub l10n: BTreeMap<String, LocalizedEntry>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Validate a pack ID (`community.midnight-shelf` or `local.ember-dusk`).
pub fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
}

/// Validate a reverse-DNS Hub pack ID required in [`ValidationProfile::HubStrict`].
///
/// Requires at least two dot-separated segments (`namespace.pack-name`) and
/// rejects the `local.*` draft namespace.
pub fn is_valid_hub_pack_id(id: &str) -> bool {
    if !is_valid_pack_id(id) || id.starts_with("local.") {
        return false;
    }
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 2
        && parts.iter().all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && seg
                    .bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
        })
}

/// Turn an arbitrary folder or pack display name into a safe lowercase slug
/// suitable for `local.<slug>`.
pub fn slugify_pack_name(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "pack".to_string()
    } else if out.len() > 64 {
        out.chars().take(64).collect()
    } else {
        out
    }
}

/// Infer pack targets from manifest blocks and folder-convention discovered assets.
pub fn infer_targets(
    manifest: &PackManifest,
    discovered: Option<&DiscoveredAssets>,
) -> Vec<PackTarget> {
    let mut desktop = manifest.seed.is_some() || manifest.desktop.is_some();
    let mut bigpicture = manifest.seed.is_some() || manifest.bigpicture.is_some();

    if let Some(assets) = discovered {
        if assets.wallpaper.is_some() || !assets.icons.is_empty() || !assets.fonts.is_empty() {
            desktop = true;
        }
        if assets.wallpaper.is_some()
            || assets.has_glyphs()
            || assets.sounds.has_any()
            || !assets.fonts.is_empty()
        {
            bigpicture = true;
        }
    }

    let mut targets = Vec::new();
    if desktop {
        targets.push(PackTarget::Desktop);
    }
    if bigpicture {
        targets.push(PackTarget::Bigpicture);
    }
    targets
}

impl PackManifest {
    /// Parse and validate `manifest.json` bytes using [`ValidationProfile::HubStrict`].
    ///
    /// Accepts both `manifest_version: 1` and `manifest_version: 2`.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        Self::parse_bytes_with_profile(bytes, ValidationProfile::HubStrict, None, None)
    }

    /// Parse and validate `manifest.json` bytes with an explicit [`ValidationProfile`],
    /// optional folder name hint (`local.<slug>`), and optional discovered assets for
    /// target auto-inference.
    pub fn parse_bytes_with_profile(
        bytes: &[u8],
        profile: ValidationProfile,
        dir_hint: Option<&str>,
        discovered: Option<&DiscoveredAssets>,
    ) -> Result<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            bail!(
                "manifest.json is {} bytes, exceeding the {} byte limit",
                bytes.len(),
                MAX_MANIFEST_BYTES
            );
        }
        let mut manifest: Self =
            serde_json::from_slice(bytes).context("parse pack manifest.json")?;
        manifest.apply_profile_defaults(profile, dir_hint, discovered);
        manifest.validate_for_profile(profile)?;
        Ok(manifest)
    }

    /// Apply local-draft defaults (`id`, `version`, inferred `targets`).
    pub fn apply_profile_defaults(
        &mut self,
        profile: ValidationProfile,
        dir_hint: Option<&str>,
        discovered: Option<&DiscoveredAssets>,
    ) {
        if profile == ValidationProfile::LocalDraft {
            if self.id.trim().is_empty() {
                let source = dir_hint
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.name);
                self.id = format!("local.{}", slugify_pack_name(source));
            }
            if self.version.trim().is_empty() {
                self.version = LOCAL_DEFAULT_VERSION.to_string();
            }
        }
        if self.targets.is_empty() && self.manifest_version == PACK_MANIFEST_VERSION_V2 {
            self.targets = infer_targets(self, discovered);
        }
    }

    /// v1 predates selective application. Unresolved draft targets still use
    /// the conventional shared palette until inference has run.
    pub fn supports_surface(&self, surface: PackTarget) -> bool {
        self.manifest_version == PACK_MANIFEST_VERSION_V1
            || self.targets.is_empty()
            || self.targets.contains(&surface)
    }

    pub fn bigpicture_seed(&self) -> Option<&ThemeSeed> {
        self.bigpicture
            .as_ref()
            .and_then(|bp| bp.seed.as_ref())
            .or(self.seed.as_ref())
    }

    /// Validate manifest invariants for `profile`.
    pub fn validate_for_profile(&self, profile: ValidationProfile) -> Result<()> {
        if !matches!(
            self.manifest_version,
            PACK_MANIFEST_VERSION_V1 | PACK_MANIFEST_VERSION_V2
        ) {
            bail!(
                "unsupported pack manifest_version {} (supported: {PACK_MANIFEST_VERSION_V1} or {PACK_MANIFEST_VERSION_V2})",
                self.manifest_version
            );
        }
        if self.name.trim().is_empty() {
            bail!("pack manifest requires a non-empty name");
        }
        match profile {
            ValidationProfile::LocalDraft => {
                if !is_valid_pack_id(&self.id) {
                    bail!("invalid pack id `{}`", self.id);
                }
                if self.version.trim().is_empty() {
                    bail!("pack manifest requires a non-empty version");
                }
            }
            ValidationProfile::HubStrict => {
                crate::public_text::manifest(self)?;
                if !is_valid_hub_pack_id(&self.id) {
                    bail!(
                        "Hub/archive pack id `{}` must be reverse-DNS (e.g. `community.my-pack`) and not `local.*`",
                        self.id
                    );
                }
                if self.version.trim().is_empty() || self.version == LOCAL_DEFAULT_VERSION {
                    bail!(
                        "Hub/archive pack manifest requires an explicit release version (got `{}`)",
                        self.version
                    );
                }
            }
        }
        if self.targets.is_empty() {
            bail!(
                "pack manifest must declare or infer at least one target (desktop or bigpicture)"
            );
        }
        if let Some(controls) = self.effective_desktop_controls() {
            if let Some(cap) = controls.accent_saturation_cap
                && !(0.0..=1.0).contains(&cap)
            {
                bail!("accent_saturation_cap must be in 0.0..=1.0 (got {cap})");
            }
            if !(0.0..=1.0).contains(&controls.contrast_boost) {
                bail!(
                    "contrast_boost must be in 0.0..=1.0 (got {})",
                    controls.contrast_boost
                );
            }
        }
        crate::options::validate(self)?;
        crate::layout::check_requirements(self)?;
        if self.extra.keys().any(|k| {
            !matches!(
                k.as_str(),
                "requires_features"
                    | "scenes"
                    | "min_irori_version"
                    | "allow_remix"
                    | "asset_credits"
            )
        }) {
            tracing::warn!(
                pack_id = %self.id,
                keys = ?self.extra.keys().collect::<Vec<_>>(),
                "ignoring unknown keys in pack manifest.json"
            );
        }
        Ok(())
    }

    /// Effective derivation controls for Desktop (`desktop.controls` overriding top-level `controls`).
    pub fn effective_desktop_controls(&self) -> Option<&DerivationControls> {
        self.desktop
            .as_ref()
            .and_then(|d| d.controls.as_ref())
            .or(self.controls.as_ref())
    }

    /// Return the localized pack name for `locale`, falling back to `self.name`.
    pub fn localized_name<'a>(&'a self, locale: &str) -> &'a str {
        resolve_localized(&self.name, &self.l10n, locale, |e| e.name.as_deref())
    }

    /// Return the localized pack description for `locale`, falling back to `self.description`.
    pub fn localized_description<'a>(&'a self, locale: &str) -> &'a str {
        resolve_localized(&self.description, &self.l10n, locale, |e| {
            e.description.as_deref()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_10_line_minimal_manifest_in_local_draft_and_rejects_in_hub_strict() {
        let minimal = br##"{
            "$schema": "https://addons.irori.app/schemas/pack-v2.schema.json",
            "manifest_version": 2,
            "name": "Ember Dusk",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }
        }"##;

        let local = PackManifest::parse_bytes_with_profile(
            minimal,
            ValidationProfile::LocalDraft,
            Some("My Ember Dusk"),
            None,
        )
        .unwrap();
        assert_eq!(local.id, "local.my-ember-dusk");
        assert_eq!(local.version, LOCAL_DEFAULT_VERSION);
        assert_eq!(
            local.targets,
            vec![PackTarget::Desktop, PackTarget::Bigpicture]
        );
        let seed = local.seed.as_ref().unwrap();
        assert_eq!(seed.mode, ThemeModePref::Auto);
        assert_eq!(seed.effective_highlight(), "#ff6b2c");
        assert!(seed.resolved_is_dark().unwrap());

        // Same minimal manifest fails HubStrict because reverse-DNS `id` and `version` are required.
        assert!(
            PackManifest::parse_bytes_with_profile(
                minimal,
                ValidationProfile::HubStrict,
                Some("My Ember Dusk"),
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn preserves_v1_manifest_compatibility_and_unknown_keys() {
        let v1 = br#"{
            "manifest_version": 1,
            "id": "community.midnight-shelf",
            "name": "Midnight Shelf",
            "version": "1.0.0",
            "targets": ["desktop", "bigpicture"],
            "future_flag": true
        }"#;
        let parsed = PackManifest::parse_bytes(v1).unwrap();
        assert_eq!(parsed.manifest_version, 1);
        assert_eq!(parsed.id, "community.midnight-shelf");
        assert!(parsed.extra.contains_key("future_flag"));
    }

    #[test]
    fn infers_targets_from_folder_conventions_only() {
        let sounds_only = br#"{
            "manifest_version": 2,
            "name": "Deck Clicks"
        }"#;
        let discovered = DiscoveredAssets::from_relative_paths([
            std::path::Path::new("sounds/move.wav"),
            std::path::Path::new("glyphs/xbox/a.svg"),
        ]);
        let parsed = PackManifest::parse_bytes_with_profile(
            sounds_only,
            ValidationProfile::LocalDraft,
            None,
            Some(&discovered),
        )
        .unwrap();
        assert_eq!(parsed.id, "local.deck-clicks");
        assert_eq!(parsed.targets, vec![PackTarget::Bigpicture]);
    }
}
