//! Structured pack validation (`ValidationReport`), WCAG diagnostics with
//! measured-vs-required contrast ratios, and `--fix` auto-repair via
//! [`DiagnosticFix::ReplaceColor`].

mod fixes;

pub use fixes::{apply_fixes_to_manifest_json, apply_fixes_to_pack_dir};

use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::contrast::{
    WCAG_ENHANCED_TEXT_MIN, WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_rgba_for_contrast,
    effective_contrast_ratio, format_hex_rgba, parse_hex_rgba,
};
use crate::discovery::{DiscoveredAssets, DiscoveredSummary};

use crate::manifest::{PackManifest, ValidationProfile, WallpaperSpec};
use crate::svg_guard::{
    MAX_RASTER_ICON_BYTES, MAX_SVG_BYTES, validate_raster_icon_bytes, validate_svg_bytes,
};
use crate::wav_guard::{WavKind, validate_wav_bytes};

/// Severity of a single pack validation diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// Machine-applicable auto-fix attached to a [`PackDiagnostic`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiagnosticFix {
    ReplaceColor {
        field_path: String,
        old_value: String,
        new_value: String,
    },
}

/// Measured vs required WCAG 2.1 contrast ratio attached to color diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContrastMeasurement {
    pub measured: f64,
    pub required: f64,
    pub foreground: String,
    pub background: String,
}

/// Single structured finding returned inside a [`ValidationReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub field_path: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<ContrastMeasurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<DiagnosticFix>,
}

/// Complete report produced by validating a pack directory or `.irori-pack.zip`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub profile: ValidationProfile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_id: Option<String>,
    pub diagnostics: Vec<PackDiagnostic>,
    pub discovered_assets: DiscoveredSummary,
}

impl ValidationReport {
    /// Returns `true` when zero `Error` diagnostics were reported.
    pub fn is_ok(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Warning)
            .count()
    }

    /// Return a summary error if any `Error` diagnostic exists.
    pub fn into_result(self) -> Result<Self> {
        if self.is_ok() {
            return Ok(self);
        }
        let first = self
            .diagnostics
            .iter()
            .find(|d| d.severity == DiagnosticSeverity::Error)
            .map(|d| format!("{}: {}", d.field_path, d.message))
            .unwrap_or_else(|| "pack validation failed".to_string());
        bail!(
            "pack validation failed with {} error(s): {first}",
            self.error_count()
        );
    }
}

/// Validate an unpacked pack directory under `profile`.
///
/// When `enforce_dir_name_match` is `true` (e.g., installed pack roots),
/// requires `manifest.id == dir_name` in [`ValidationProfile::HubStrict`].
pub fn validate_pack_dir_with_options(
    pack_dir: &Path,
    profile: ValidationProfile,
    enforce_dir_name_match: bool,
) -> ValidationReport {
    let mut diagnostics = Vec::new();
    let discovered = match DiscoveredAssets::discover_dir(pack_dir) {
        Ok(d) => d,
        Err(e) => {
            diagnostics.push(error_diag("pack.fs", ".", format!("{e:#}")));
            return ValidationReport {
                profile,
                pack_id: None,
                diagnostics,
                discovered_assets: DiscoveredSummary::default(),
            };
        }
    };

    let dir_name = pack_dir
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_owned);

    let raw_manifest = match crate::trial::load_project_manifest_bytes(pack_dir) {
        Ok(bytes) => bytes,
        Err(e) => {
            let code = if pack_dir.join("pack.ts").is_file()
                || pack_dir.join("pack.mjs").is_file()
                || pack_dir.join("manifest.jsonc").is_file()
            {
                "pack.compile"
            } else {
                "manifest.read"
            };
            diagnostics.push(error_diag(code, "manifest.json", format!("{e:#}")));
            return ValidationReport {
                profile,
                pack_id: None,
                diagnostics,
                discovered_assets: discovered.summary(),
            };
        }
    };

    let manifest = match PackManifest::parse_bytes_with_profile(
        &raw_manifest,
        profile,
        dir_name.as_deref(),
        Some(&discovered),
    ) {
        Ok(m) => m,
        Err(e) => {
            diagnostics.push(error_diag(
                "manifest.invalid",
                "manifest.json",
                format!("{e:#}"),
            ));
            return ValidationReport {
                profile,
                pack_id: None,
                diagnostics,
                discovered_assets: discovered.summary(),
            };
        }
    };

    // Check release metadata on the same parsed manifest. Avoid scanning assets twice.
    if profile == ValidationProfile::LocalDraft
        && let Err(err) = manifest.validate_for_profile(ValidationProfile::HubStrict)
    {
        diagnostics.push(PackDiagnostic {
            severity: DiagnosticSeverity::Warning,
            code: "manifest.draft_only".into(),
            field_path: "manifest.json".into(),
            message: err.to_string(),
            contrast: None,
            fix: None,
        });
    }

    if enforce_dir_name_match
        && profile == ValidationProfile::HubStrict
        && dir_name.as_deref() != Some(manifest.id.as_str())
    {
        diagnostics.push(error_diag(
            "manifest.id_dir_mismatch",
            "id",
            format!(
                "manifest id `{}` does not match directory name `{}`",
                manifest.id,
                dir_name.as_deref().unwrap_or("<unknown>")
            ),
        ));
    }

    check_contents(pack_dir, &manifest, &discovered, &mut diagnostics);
    let mut discovered_assets = discovered.summary();
    discovered_assets.has_preview = crate::preview::path(&manifest, &discovered).is_some()
        && !diagnostics.iter().any(|d| d.field_path == "assets.preview");
    ValidationReport {
        profile,
        pack_id: Some(manifest.id),
        diagnostics,
        discovered_assets,
    }
}

/// Reuse parsed data so live edits cannot swap the manifest between
/// diagnostics and publication and an asset tree is only discovered once.
pub(crate) fn check_contents(
    pack_dir: &Path,
    manifest: &PackManifest,
    discovered: &DiscoveredAssets,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    crate::home::diagnose(manifest, diagnostics);
    crate::layout::diagnose(manifest, diagnostics);
    crate::wallpaper::diagnose(manifest, diagnostics);
    validate_manifest_colors(manifest, diagnostics);
    validate_v1_external_palettes(pack_dir, manifest, diagnostics);
    validate_wallpapers(pack_dir, manifest, diagnostics);
    if let Some(path) = crate::preview::path(manifest, discovered)
        && let Err(error) = crate::preview::check(pack_dir, path)
    {
        let mut diagnostic = error_diag("preview.invalid", "assets.preview", format!("{error:#}"));
        // A conventional thumbnail may predate preview support. Keep the pack usable.
        if manifest.assets.preview.is_none() {
            diagnostic.severity = DiagnosticSeverity::Warning;
        }
        diagnostics.push(diagnostic);
    }
    validate_discovered_icons_and_glyphs(pack_dir, discovered, diagnostics);
    validate_discovered_fonts(pack_dir, manifest, discovered, diagnostics);
    validate_discovered_sounds(pack_dir, discovered, diagnostics);
}

/// Validate an unpacked pack directory under `profile` without requiring the
/// local folder name to equal `manifest.id` (suitable for authoring folders and
/// `pack check` / `pack build`).
pub fn validate_pack_dir(pack_dir: &Path, profile: ValidationProfile) -> ValidationReport {
    validate_pack_dir_with_options(pack_dir, profile, false)
}

fn validate_manifest_colors(manifest: &PackManifest, diagnostics: &mut Vec<PackDiagnostic>) {
    let boost = manifest
        .effective_desktop_controls()
        .map_or(0.0, |c| f64::from(c.contrast_boost.clamp(0.0, 1.0)));
    let min_text = WCAG_TEXT_MIN + (WCAG_ENHANCED_TEXT_MIN - WCAG_TEXT_MIN) * boost;
    let min_ui = WCAG_UI_MIN + (WCAG_TEXT_MIN - WCAG_UI_MIN) * boost;

    let mut check_seed = |prefix: &str, seed: &crate::ThemeSeed, text: f64, ui: f64| {
        for (key, color) in [
            ("background", &seed.background),
            ("surface", &seed.surface),
            ("foreground", &seed.foreground),
            ("accent", &seed.accent),
        ] {
            check_color_syntax(&format!("{prefix}.{key}"), color, diagnostics);
        }
        for base in [&seed.background, &seed.surface] {
            check_contrast_pair(
                &format!("{prefix}.foreground"),
                &seed.foreground,
                base,
                text,
                diagnostics,
            );
        }
        check_contrast_pair(
            &format!("{prefix}.accent"),
            &seed.accent,
            &seed.background,
            ui,
            diagnostics,
        );
        if let Some(hl) = &seed.highlight {
            let key = format!("{prefix}.highlight");
            check_color_syntax(&key, hl, diagnostics);
            check_contrast_pair(&key, hl, &seed.background, ui, diagnostics);
        }
    };
    if let Some(seed) = &manifest.seed {
        check_seed("seed", seed, min_text, min_ui);
    }
    if let Some(seed) = manifest.bigpicture.as_ref().and_then(|bp| bp.seed.as_ref()) {
        check_seed("bigpicture.seed", seed, WCAG_TEXT_MIN, WCAG_UI_MIN);
    }

    if let Some(desktop) = &manifest.desktop {
        let base_bg = desktop
            .colors
            .get("background")
            .or_else(|| manifest.seed.as_ref().map(|s| &s.background));
        for (k, v) in &desktop.colors {
            check_color_syntax(&format!("desktop.colors.{k}"), v, diagnostics);
        }
        if let (Some(fg), Some(bg)) = (desktop.colors.get("foreground"), base_bg) {
            check_contrast_pair("desktop.colors.foreground", fg, bg, min_text, diagnostics);
        }
        if let (Some(p_fg), Some(p_bg)) = (
            desktop.colors.get("primary.foreground"),
            desktop.colors.get("primary.background"),
        ) {
            check_contrast_pair(
                "desktop.colors.primary.foreground",
                p_fg,
                p_bg,
                min_text,
                diagnostics,
            );
        }
        if let (Some(s_fg), Some(s_bg)) = (
            desktop.colors.get("sidebar.foreground"),
            desktop.colors.get("sidebar.background"),
        ) {
            check_contrast_pair(
                "desktop.colors.sidebar.foreground",
                s_fg,
                s_bg,
                min_text,
                diagnostics,
            );
        }
    }

    if let Some(bp) = &manifest.bigpicture {
        if let Some(accent) = &bp.accent {
            check_color_syntax("bigpicture.accent", accent, diagnostics);
            if let Some(bg) = manifest.bigpicture_seed().map(|s| s.background.as_str()) {
                check_contrast_pair("bigpicture.accent", accent, bg, min_ui, diagnostics);
            }
        }
        if let Some(surface) = &bp.surface {
            check_color_syntax("bigpicture.surface", surface, diagnostics);
        }
        if let Some(osk) = &bp.osk_key {
            check_color_syntax("bigpicture.osk_key", osk, diagnostics);
        }
    }
}

fn check_color_syntax(field_path: &str, raw: &str, diagnostics: &mut Vec<PackDiagnostic>) {
    if let Err(e) = parse_hex_rgba(raw) {
        diagnostics.push(error_diag("color.invalid", field_path, format!("{e:#}")));
    }
}

fn check_contrast_pair(
    field_path: &str,
    fg_hex: &str,
    bg_hex: &str,
    min_ratio: f64,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    let (Ok(fg), Ok(bg)) = (parse_hex_rgba(fg_hex), parse_hex_rgba(bg_hex)) else {
        return;
    };
    let measured = effective_contrast_ratio(fg, bg);
    if measured < min_ratio {
        let fixed = adjust_rgba_for_contrast(fg, bg, min_ratio);
        let new_hex = format_hex_rgba(fixed);
        diagnostics.push(PackDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: "contrast.too_low".to_string(),
            field_path: field_path.to_string(),
            message: format!(
                "contrast {measured:.2}:1 for `{fg_hex}` on `{bg_hex}` is below required {min_ratio:.1}:1 (suggested `{new_hex}`)"
            ),
            contrast: Some(ContrastMeasurement {
                measured,
                required: min_ratio,
                foreground: fg_hex.to_string(),
                background: bg_hex.to_string(),
            }),
            fix: Some(DiagnosticFix::ReplaceColor {
                field_path: field_path.to_string(),
                old_value: fg_hex.to_string(),
                new_value: new_hex,
            }),
        });
    }
}

fn validate_v1_external_palettes(
    pack_dir: &Path,
    manifest: &PackManifest,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    for (field, rel_opt) in [
        (
            "desktop.palette",
            manifest.desktop.as_ref().and_then(|d| d.palette.as_deref()),
        ),
        (
            "bigpicture.theme",
            manifest
                .bigpicture
                .as_ref()
                .and_then(|b| b.theme.as_deref()),
        ),
    ] {
        let Some(rel) = rel_opt else {
            continue;
        };
        let palette = match crate::composition::external::read(pack_dir, rel) {
            Err(error) => {
                diagnostics.push(error_diag("palette.read", field, format!("{error:#}")));
                continue;
            }
            Ok(None) => {
                let mut diag = error_diag(
                    "palette.incomplete",
                    field,
                    "No usable palette. Provide background or surface and foreground or text."
                        .into(),
                );
                diag.severity = DiagnosticSeverity::Warning;
                diagnostics.push(diag);
                continue;
            }
            Ok(Some(p)) => p,
        };
        let seed = &palette.seed;
        let label = |key: &str| format!("{rel}:{}{key}", palette.prefix);
        check_contrast_pair(
            &label(palette.foreground_key),
            &seed.foreground,
            &seed.background,
            WCAG_TEXT_MIN,
            diagnostics,
        );
        if seed.foreground != seed.accent {
            check_contrast_pair(
                &label("accent"),
                &seed.accent,
                &seed.background,
                WCAG_UI_MIN,
                diagnostics,
            );
        }
        if let Some(hl) = &seed.highlight {
            check_contrast_pair(
                &label("highlight"),
                hl,
                &seed.background,
                WCAG_UI_MIN,
                diagnostics,
            );
        }
    }
}

fn validate_wallpapers(
    pack_dir: &Path,
    manifest: &PackManifest,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    let specs = [
        (
            "desktop.wallpaper",
            manifest.desktop.as_ref().and_then(|d| d.wallpaper.as_ref()),
        ),
        (
            "bigpicture.background",
            manifest
                .bigpicture
                .as_ref()
                .and_then(|b| b.background.as_ref()),
        ),
    ];
    for (field, spec_opt) in specs {
        let Some(spec) = spec_opt else {
            continue;
        };
        match spec {
            WallpaperSpec::Solid { color: Some(c) } => check_color_syntax(field, c, diagnostics),
            WallpaperSpec::Gradient { stops, angle } => {
                if !(2..=8).contains(&stops.len()) {
                    diagnostics.push(error_diag(
                        "wallpaper.gradient_stops",
                        field,
                        format!(
                            "gradient requires 2..=8 color stops (found {})",
                            stops.len()
                        ),
                    ));
                }
                if *angle > 360 {
                    diagnostics.push(error_diag(
                        "wallpaper.gradient_angle",
                        field,
                        format!("gradient angle {angle} exceeds 360"),
                    ));
                }
                for (i, stop) in stops.iter().enumerate() {
                    check_color_syntax(&format!("{field}.stops[{i}]"), stop, diagnostics);
                }
            }
            WallpaperSpec::Image { path, .. } => {
                let Some(clean) =
                    irori_core_io::archive_guard::relative_entry_path(Path::new(path))
                else {
                    diagnostics.push(error_diag(
                        "path.unsafe",
                        field,
                        format!("unsafe wallpaper path `{path}`"),
                    ));
                    continue;
                };
                let full = pack_dir.join(&clean);
                let mut cur = pack_dir.to_path_buf();
                let mut symlink_found = false;
                for comp in clean.components() {
                    cur.push(comp);
                    if let Ok(m) = std::fs::symlink_metadata(&cur)
                        && m.file_type().is_symlink()
                    {
                        symlink_found = true;
                        break;
                    }
                }
                if symlink_found {
                    diagnostics.push(error_diag(
                        "path.unsafe",
                        field,
                        format!("referenced wallpaper `{path}` must not be a symlink"),
                    ));
                    continue;
                }
                match std::fs::symlink_metadata(&full) {
                    Ok(m) if m.file_type().is_file() => {
                        if let Err(err) = crate::wallpaper::picture(pack_dir, path, 0.) {
                            diagnostics.push(error_diag(
                                "wallpaper.invalid",
                                field,
                                format!("cannot decode wallpaper: {err}"),
                            ));
                        }
                    }
                    _ => {
                        diagnostics.push(error_diag(
                            "wallpaper.missing",
                            field,
                            format!("referenced wallpaper `{path}` does not exist"),
                        ));
                    }
                }
            }
            WallpaperSpec::Solid { color: None } | WallpaperSpec::GameArt { .. } => {}
        }
    }
}

fn validate_discovered_icons_and_glyphs(
    pack_dir: &Path,
    discovered: &DiscoveredAssets,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    for rel in discovered.icons.all_paths() {
        let field = rel.to_string_lossy().replace('\\', "/");
        match read_bounded_no_symlink(&pack_dir.join(rel), MAX_SVG_BYTES)
            .and_then(|bytes| validate_svg_bytes(&bytes))
        {
            Ok(_) => {}
            Err(e) => diagnostics.push(error_diag("svg.invalid", &field, format!("{e:#}"))),
        }
    }

    for buttons in discovered.glyphs.values() {
        for rel in buttons.values() {
            let field = rel.to_string_lossy().replace('\\', "/");
            let is_svg = rel
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
            let res = if is_svg {
                read_bounded_no_symlink(&pack_dir.join(rel), MAX_SVG_BYTES)
                    .and_then(|bytes| validate_svg_bytes(&bytes).map(|_| ()))
            } else {
                read_bounded_no_symlink(&pack_dir.join(rel), MAX_RASTER_ICON_BYTES)
                    .and_then(|bytes| validate_raster_icon_bytes(&bytes).map(|_| ()))
            };
            if let Err(e) = res {
                diagnostics.push(error_diag("glyph.invalid", &field, format!("{e:#}")));
            }
        }
    }
}

fn validate_discovered_fonts(
    pack_dir: &Path,
    manifest: &PackManifest,
    discovered: &DiscoveredAssets,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    match crate::typeface::inspect(pack_dir, manifest, discovered) {
        Err(e) => diagnostics.push(error_diag("font.invalid", "assets.fonts", format!("{e:#}"))),
        Ok(available) => {
            for (field, found) in ["desktop.font", "bigpicture.font"]
                .into_iter()
                .zip(available)
            {
                if !found {
                    let mut issue = error_diag(
                        "font.missing",
                        field,
                        format!(
                            "{field}: choose a bundled family or file from assets.fonts or fonts/"
                        ),
                    );
                    if !manifest
                        .extra
                        .get("requires_features")
                        .and_then(|v| v.as_array())
                        .is_some_and(|items| items.iter().any(|item| item == field))
                    {
                        issue.severity = DiagnosticSeverity::Warning;
                    }
                    diagnostics.push(issue);
                }
            }
        }
    }
}

fn validate_discovered_sounds(
    pack_dir: &Path,
    discovered: &DiscoveredAssets,
    diagnostics: &mut Vec<PackDiagnostic>,
) {
    for rel in &discovered.sounds.wav_cues {
        let field = rel.to_string_lossy().replace('\\', "/");
        let res = read_bounded_no_symlink(&pack_dir.join(rel), WavKind::Cue.max_bytes())
            .and_then(|bytes| validate_wav_bytes(&bytes, WavKind::Cue).map(|_| ()));
        if let Err(e) = res {
            diagnostics.push(error_diag("wav.invalid", &field, format!("{e:#}")));
        }
    }
    if let Some(intro) = &discovered.sounds.intro {
        let field = intro.to_string_lossy().replace('\\', "/");
        let res = read_bounded_no_symlink(&pack_dir.join(intro), WavKind::Intro.max_bytes())
            .and_then(|bytes| validate_wav_bytes(&bytes, WavKind::Intro).map(|_| ()));
        if let Err(e) = res {
            diagnostics.push(error_diag("wav.invalid", &field, format!("{e:#}")));
        }
    }
}

/// Resolve a pack-relative asset without accepting linked parent directories.
pub(crate) fn read_pack_file(root: &Path, path: &str, limit: usize) -> Result<Vec<u8>> {
    let clean = irori_core_io::archive_guard::relative_entry_path(Path::new(path))
        .context("invalid pack path")?;
    let mut full = root.to_path_buf();
    for part in clean.components() {
        if !std::fs::symlink_metadata(&full)?.is_dir() {
            bail!("pack asset has a linked or invalid parent");
        }
        full.push(part);
    }
    read_bounded_no_symlink(&full, limit)
}

pub fn read_bounded_no_symlink(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    let meta =
        std::fs::symlink_metadata(path).with_context(|| format!("inspect {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!(
            "{} must be a regular file (symlinks forbidden)",
            path.display()
        );
    }
    if meta.len() > max_bytes as u64 {
        bail!(
            "{} is {} bytes, exceeding limit of {max_bytes} bytes",
            path.display(),
            meta.len()
        );
    }
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .with_context(|| format!("read {}", path.display()))?;
    if buf.len() > max_bytes {
        bail!("{} exceeds {max_bytes} byte limit", path.display());
    }
    Ok(buf)
}

fn error_diag(code: &str, field_path: &str, message: String) -> PackDiagnostic {
    PackDiagnostic {
        severity: DiagnosticSeverity::Error,
        code: code.to_string(),
        field_path: field_path.to_string(),
        message,
        contrast: None,
        fix: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_low_contrast_with_replace_color_fix_and_auto_repairs() {
        let tmp = tempfile::tempdir().unwrap();
        let pack_dir = tmp.path().join("ember-low");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(
            pack_dir.join("manifest.json"),
            r##"{
                "manifest_version": 2,
                "name": "Ember Low",
                "seed": {
                    "background": "#121016",
                    "surface": "#1c1824",
                    "foreground": "#222026",
                    "accent": "#2a2024"
                }
            }"##,
        )
        .unwrap();

        let report = validate_pack_dir(&pack_dir, ValidationProfile::LocalDraft);
        assert!(!report.is_ok());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.field_path == "seed.foreground"
                    && d.contrast.is_some()
                    && d.fix.is_some())
        );

        let fixed_count = apply_fixes_to_pack_dir(&pack_dir, &report.diagnostics).unwrap();
        assert!(fixed_count >= 2);

        let recheck = validate_pack_dir(&pack_dir, ValidationProfile::LocalDraft);
        assert!(
            recheck.is_ok(),
            "expected pack to pass after --fix, got: {:?}",
            recheck.diagnostics
        );
    }

    #[test]
    fn independent_seed_reports_its_own_field_paths() {
        let mut m = PackManifest::parse_bytes_with_profile(
            include_bytes!("../examples/aurora/manifest.json"),
            ValidationProfile::HubStrict,
            None,
            None,
        )
        .unwrap();
        let mut s = m.seed.clone().unwrap();
        s.foreground = s.background.clone();
        s.accent = "invalid".into();
        m.bigpicture.get_or_insert_default().seed = Some(s);
        let mut diagnostics = Vec::new();
        validate_manifest_colors(&m, &mut diagnostics);
        for field in ["bigpicture.seed.foreground", "bigpicture.seed.accent"] {
            assert!(diagnostics.iter().any(|d| d.field_path == field));
        }
    }
}

mod widget_art;
pub use widget_art::save_widget_art;
