//! Lossless converter from legacy Big Picture `.irori-theme.json` files
//! (`format: "irori-bigpicture-theme"`, `version: 1`) into unified Pack v2
//! manifests and extracted wallpaper assets.

use std::io::Cursor;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;

use crate::contrast::{format_hex_rgb, parse_hex_lenient};
use crate::manifest::{
    BigPicturePackConfig, BpCoverStyle, LOCAL_DEFAULT_VERSION, PACK_MANIFEST_VERSION_V2,
    PACK_SCHEMA_URL, PackAssets, PackManifest, PackTarget, ThemeModePref, ThemeSeed, WallpaperSpec,
    slugify_pack_name,
};

/// Maximum legacy `.irori-theme.json` file size (12 MiB).
pub const MAX_LEGACY_THEME_BYTES: usize = 12 * 1024 * 1024;
/// Maximum embedded picture payload size (8 MiB, matching legacy Big Picture limit).
pub const MAX_LEGACY_PICTURE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum embedded picture side length in pixels.
pub const MAX_LEGACY_PICTURE_SIDE: u32 = 8192;

const LEGACY_FORMAT: &str = "irori-bigpicture-theme";
const DEFAULT_BG: &str = "#0c0e12";
const DEFAULT_SURFACE: &str = "#141820";
const DEFAULT_FG: &str = "#f1f3f5";
const DEFAULT_ACCENT: &str = "#ff6b2c";

/// Result of converting a `.irori-theme.json` document into a Pack v2 bundle.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertedPack {
    pub manifest: PackManifest,
    /// Extracted embedded picture (`filename`, `raw_bytes`), e.g. `("wallpaper.png", bytes)`.
    pub wallpaper_asset: Option<(String, Vec<u8>)>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LegacyThemeFile {
    format: String,
    version: u32,
    name: String,
    author: String,
    layout: Option<String>,
    colors: LegacyColors,
    font: Option<String>,
    background: Option<LegacyBackground>,
    covers: LegacyCovers,
    shelves: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LegacyColors {
    background: Option<String>,
    foreground: Option<String>,
    accent: Option<String>,
    surface: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LegacyBackground {
    kind: String,
    from: Option<String>,
    to: Option<String>,
    angle: Option<u16>,
    image: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LegacyCovers {
    shape: Option<String>,
    size: Option<String>,
    corners: Option<String>,
}

/// Convert a legacy `.irori-theme.json` string into a v2 [`ConvertedPack`].
///
/// If `pack_id_override` is `None`, assigns `local.<slug(name)>` and
/// `version = "0.0.0-local"`.
pub fn convert_legacy_theme_json(
    raw_json: &str,
    pack_id_override: Option<&str>,
) -> Result<ConvertedPack> {
    if raw_json.len() > MAX_LEGACY_THEME_BYTES {
        bail!(
            "legacy theme file is {} bytes, exceeding {MAX_LEGACY_THEME_BYTES} byte limit",
            raw_json.len()
        );
    }
    let file: LegacyThemeFile =
        serde_json::from_str(raw_json).context("parse legacy .irori-theme.json")?;
    if file.format != LEGACY_FORMAT || file.version == 0 {
        bail!("not a valid `{LEGACY_FORMAT}` file");
    }
    if file.version > 1 {
        bail!("unsupported legacy theme version {}", file.version);
    }
    let name = file.name.trim();
    if name.is_empty() {
        bail!("legacy theme requires a non-empty name");
    }

    let normalize_color = |raw: Option<&str>, fallback: &str| -> Result<String> {
        match raw {
            Some(c) => {
                let (r, g, b, _) = parse_hex_lenient(c)?;
                Ok(format_hex_rgb((r, g, b)))
            }
            None => Ok(fallback.to_string()),
        }
    };

    let bg = normalize_color(file.colors.background.as_deref(), DEFAULT_BG)?;
    let surface = normalize_color(file.colors.surface.as_deref(), DEFAULT_SURFACE)?;
    let fg = normalize_color(file.colors.foreground.as_deref(), DEFAULT_FG)?;
    let accent = normalize_color(file.colors.accent.as_deref(), DEFAULT_ACCENT)?;

    let seed = ThemeSeed {
        mode: ThemeModePref::Auto,
        background: bg,
        surface: surface.clone(),
        foreground: fg,
        accent: accent.clone(),
        highlight: None,
    };

    let (background_spec, wallpaper_asset) = convert_background(file.background.as_ref())?;

    let covers = if file.covers.shape.is_some()
        || file.covers.size.is_some()
        || file.covers.corners.is_some()
    {
        Some(BpCoverStyle {
            shape: file.covers.shape,
            size: file.covers.size,
            corners: file.covers.corners,
            expand_focused_cover: None,
        })
    } else {
        None
    };

    let bigpicture = BigPicturePackConfig {
        seed: None,
        theme: None,
        layout_preset: file.layout,
        carousel_density: None,
        spotlight_height: None,
        glass_opacity: None,
        accent: file
            .colors
            .accent
            .as_deref()
            .map(|c| normalize_color(Some(c), DEFAULT_ACCENT))
            .transpose()?,
        surface: file
            .colors
            .surface
            .as_deref()
            .map(|c| normalize_color(Some(c), DEFAULT_SURFACE))
            .transpose()?,
        osk_key: None,
        auto_accent: None,
        font: file.font,
        background: background_spec,
        covers,
        focus: None,
        shelves: file.shelves,
        extra: Default::default(),
    };

    let (id, version) = match pack_id_override {
        Some(explicit) => (explicit.to_string(), "1.0.0".to_string()),
        None => (
            format!("local.{}", slugify_pack_name(name)),
            LOCAL_DEFAULT_VERSION.to_string(),
        ),
    };

    let manifest = PackManifest {
        options: None,
        schema: Some(PACK_SCHEMA_URL.to_string()),
        manifest_version: PACK_MANIFEST_VERSION_V2,
        id,
        name: name.to_string(),
        description: String::new(),
        version,
        author: file.author.trim().to_string(),
        license: String::new(),
        targets: vec![PackTarget::Bigpicture, PackTarget::Desktop],
        seed: Some(seed),
        controls: None,
        desktop: None,
        bigpicture: Some(bigpicture),
        assets: PackAssets::default(),
        l10n: Default::default(),
        extra: Default::default(),
    };

    Ok(ConvertedPack {
        manifest,
        wallpaper_asset,
    })
}

/// Write a [`ConvertedPack`] to `dest_dir` as `manifest.json` plus any extracted wallpaper.
pub fn write_converted_pack(converted: &ConvertedPack, dest_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("create converted pack dir {}", dest_dir.display()))?;
    let json = serde_json::to_string_pretty(&converted.manifest)
        .context("serialize converted pack manifest")?;
    std::fs::write(dest_dir.join("manifest.json"), format!("{json}\n"))
        .context("write converted manifest.json")?;
    if let Some((filename, bytes)) = &converted.wallpaper_asset {
        let Some(clean) = irori_core_io::archive_guard::relative_entry_path(Path::new(filename))
        else {
            bail!("unsafe wallpaper asset filename `{filename}`");
        };
        std::fs::write(dest_dir.join(clean), bytes).context("write extracted wallpaper")?;
    }
    Ok(())
}

type ConvertedBackground = (Option<WallpaperSpec>, Option<(String, Vec<u8>)>);

fn convert_background(bg: Option<&LegacyBackground>) -> Result<ConvertedBackground> {
    let Some(bg) = bg else {
        return Ok((None, None));
    };
    match bg.kind.as_str() {
        "" | "art" => Ok((
            Some(WallpaperSpec::GameArt {
                blur_px: None,
                dim: None,
            }),
            None,
        )),
        "solid" => Ok((Some(WallpaperSpec::Solid { color: None }), None)),
        "gradient" => {
            let from_raw = bg
                .from
                .as_deref()
                .context("legacy gradient background missing `from`")?;
            let to_raw = bg
                .to
                .as_deref()
                .context("legacy gradient background missing `to`")?;
            let from = parse_hex_lenient(from_raw)?;
            let to = parse_hex_lenient(to_raw)?;
            let angle = bg.angle.unwrap_or(180);
            if angle > 360 {
                bail!("legacy gradient angle {angle} exceeds 360");
            }
            Ok((
                Some(WallpaperSpec::Gradient {
                    stops: vec![
                        format_hex_rgb((from.0, from.1, from.2)),
                        format_hex_rgb((to.0, to.1, to.2)),
                    ],
                    angle,
                }),
                None,
            ))
        }
        "picture" => {
            let url = bg
                .image
                .as_deref()
                .context("legacy picture background must embed a data: URL")?;
            let (ext, bytes) = decode_embedded_picture(url)?;
            let filename = format!("wallpaper.{ext}");
            Ok((
                Some(WallpaperSpec::Image {
                    path: filename.clone(),
                    fit: None,
                    blur_px: None,
                    opacity: None,
                    dim: None,
                }),
                Some((filename, bytes)),
            ))
        }
        other => bail!("unsupported legacy background kind `{other}`"),
    }
}

fn decode_embedded_picture(url: &str) -> Result<(&'static str, Vec<u8>)> {
    let rest = url
        .trim()
        .strip_prefix("data:")
        .context("embedded picture must start with `data:`")?;
    let (mime, b64) = rest
        .split_once(";base64,")
        .context("embedded picture must be base64 encoded")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
        bail!("unsupported embedded picture MIME type `{mime}`");
    }
    if b64.len() / 4 * 3 > MAX_LEGACY_PICTURE_BYTES + 3 {
        bail!("embedded picture exceeds {MAX_LEGACY_PICTURE_BYTES} byte limit");
    }
    let bytes = BASE64
        .decode(b64.trim())
        .context("decode base64 embedded picture")?;
    if bytes.len() > MAX_LEGACY_PICTURE_BYTES {
        bail!("embedded picture exceeds {MAX_LEGACY_PICTURE_BYTES} byte limit");
    }
    let reader = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .context("identify embedded picture format")?;
    let ext = match reader.format() {
        Some(image::ImageFormat::Png) => "png",
        Some(image::ImageFormat::Jpeg) => "jpg",
        Some(image::ImageFormat::WebP) => "webp",
        other => bail!("unsupported embedded picture bytes format: {other:?}"),
    };
    let (w, h) = reader
        .into_dimensions()
        .context("read embedded picture dimensions")?;
    if w == 0 || h == 0 || w > MAX_LEGACY_PICTURE_SIDE || h > MAX_LEGACY_PICTURE_SIDE {
        bail!("embedded picture dimensions {w}x{h} out of allowed bounds");
    }
    Ok((ext, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 107, 44, 255]));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    #[test]
    fn converts_hearth_and_embedded_picture_losslessly() {
        let hearth = r##"{
            "format": "irori-bigpicture-theme",
            "version": 1,
            "name": "Hearth",
            "author": "Irori",
            "layout": "cinema",
            "colors": {
                "background": "#16100d",
                "foreground": "#f6e9df",
                "accent": "#ff8a3d",
                "surface": "#241914"
            },
            "font": "irori",
            "background": { "kind": "gradient", "from": "#16100d", "to": "#241914", "angle": 135 },
            "covers": { "shape": "portrait", "size": "large", "corners": "round" },
            "shelves": ["continue_playing", "installed"]
        }"##;
        let converted = convert_legacy_theme_json(hearth, Some("community.hearth")).unwrap();
        assert_eq!(converted.manifest.manifest_version, 2);
        assert_eq!(converted.manifest.id, "community.hearth");
        assert_eq!(converted.manifest.author, "Irori");
        let seed = converted.manifest.seed.as_ref().unwrap();
        assert_eq!(seed.background, "#16100d");
        assert_eq!(seed.surface, "#241914");
        assert_eq!(seed.foreground, "#f6e9df");
        assert_eq!(seed.accent, "#ff8a3d");
        let bp = converted.manifest.bigpicture.as_ref().unwrap();
        assert_eq!(bp.layout_preset.as_deref(), Some("cinema"));
        assert_eq!(bp.font.as_deref(), Some("irori"));
        assert_eq!(
            bp.shelves.as_deref(),
            Some(&["continue_playing".to_string(), "installed".to_string()][..])
        );
        assert!(matches!(
            bp.background,
            Some(WallpaperSpec::Gradient { angle: 135, .. })
        ));

        // Embedded picture roundtrip into wallpaper.png.
        let png = tiny_png_bytes();
        let data_url = format!("data:image/png;base64,{}", BASE64.encode(&png));
        let pic_json = format!(
            r##"{{
                "format": "irori-bigpicture-theme",
                "version": 1,
                "name": "Photo Theme",
                "background": {{ "kind": "picture", "image": "{data_url}" }}
            }}"##
        );
        let pic_conv = convert_legacy_theme_json(&pic_json, None).unwrap();
        assert_eq!(pic_conv.manifest.id, "local.photo-theme");
        let (fname, bytes) = pic_conv.wallpaper_asset.as_ref().unwrap();
        assert_eq!(fname, "wallpaper.png");
        assert_eq!(bytes, &png);

        let tmp = tempfile::tempdir().unwrap();
        write_converted_pack(&pic_conv, tmp.path()).unwrap();
        assert!(tmp.path().join("manifest.json").is_file());
        assert!(tmp.path().join("wallpaper.png").is_file());
    }
}
