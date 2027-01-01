//! Game icons for shortcuts: picks the best source art, converts it to a
//! square PNG and stores it under Irori's data directory.
//!
//! Precedence: a user's custom icon (`GameInfo::custom_art_icon`) always wins;
//! otherwise, with `iroriShortcutIconFromExe`, a Windows program's own icon
//! ([`super::pe_icon`]) comes before store art, stored apart from the art's so
//! turning the setting off or on takes effect cleanly.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow};
use image::{DynamicImage, GenericImageView as _, ImageFormat, RgbaImage, imageops};
use irori_core::{GameInfo, Paths, Runner};
use md5::{Digest as _, Md5};
use serde::Deserialize;

use crate::util;

/// Edge length of generated icons, in pixels.
const ICON_SIZE: u32 = 256;

/// Standard hicolor icon sizes Steam populates on Linux, largest first.
const STEAM_HICOLOR_SIZES: [&str; 7] = [
    "256x256", "128x128", "96x96", "64x64", "48x48", "32x32", "16x16",
];

/// `<data>/icons`, owned by Irori.
pub fn icons_dir() -> PathBuf {
    icons_dir_in(Paths::get())
}

/// `<data>/icons` under `paths`.
pub fn icons_dir_in(paths: &Paths) -> PathBuf {
    paths.data.join("icons")
}

/// `<data>/custom-icons`, holding user-chosen icons extracted from `.exe` files.
/// Stored separately from `<data>/icons` so removing shortcuts never deletes a
/// user's chosen game icon.
pub fn custom_icons_dir() -> PathBuf {
    custom_icons_dir_in(Paths::get())
}

/// `<data>/custom-icons` under `paths`.
pub fn custom_icons_dir_in(paths: &Paths) -> PathBuf {
    paths.data.join("custom-icons")
}

/// Sibling stamp recording which source produced `png`.
fn stamp_path(png: &Path) -> PathBuf {
    png.with_extension("source")
}

/// Where the icon of a game lives.
pub fn icon_path(game: &GameInfo) -> PathBuf {
    icon_path_in(Paths::get(), game)
}

/// Where the icon of a game lives under `paths`.
pub fn icon_path_in(paths: &Paths, game: &GameInfo) -> PathBuf {
    icons_dir_in(paths).join(format!(
        "{}-{}.png",
        game.runner().id(),
        irori_core::paths::sanitize(&game.app_name)
    ))
}

/// Where the icon taken from a game's program lives.
pub fn exe_icon_path(game: &GameInfo) -> PathBuf {
    exe_icon_path_in(Paths::get(), game)
}

/// Where the icon taken from a game's program lives under `paths`.
pub fn exe_icon_path_in(paths: &Paths, game: &GameInfo) -> PathBuf {
    icons_dir_in(paths).join(format!(
        "{}-{}-exe.png",
        game.runner().id(),
        irori_core::paths::sanitize(&game.app_name)
    ))
}

/// The Windows program of an installed game, when it is one.
pub fn windows_program(game: &GameInfo) -> Option<PathBuf> {
    let install = game.install.as_ref()?;
    let exe = Path::new(&install.executable);
    if !exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    Some(if exe.is_absolute() {
        exe.to_path_buf()
    } else {
        Path::new(&install.install_path).join(exe)
    })
}

/// Local file fingerprint (`path|size|mtime_secs`).
async fn local_file_stamp(prefix: &str, path: &Path) -> Option<String> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!(
        "{prefix}:{}|{}|{mtime}",
        path.display(),
        meta.len()
    ))
}

/// Resolve a local path from a `file://` URL or filesystem path string.
fn local_source_path(source: &str) -> Option<PathBuf> {
    let source = source.trim();
    if source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("data:")
    {
        return None;
    }
    Some(match source.strip_prefix("file://") {
        Some(p) => PathBuf::from(util::decode_component(p).unwrap_or_else(|| p.to_string())),
        None => irori_core::paths::expand_home(source),
    })
}

/// Fingerprint of an image source (URL or local file with size + mtime).
async fn source_stamp(prefix: &str, source: &str) -> String {
    let trimmed = source.trim();
    if let Some(path) = local_source_path(trimmed)
        && let Some(stamp) = local_file_stamp(prefix, &path).await
    {
        return stamp;
    }
    format!("{prefix}:{trimmed}")
}

/// Whether `target` exists and its sibling stamp matches `expected`.
async fn cached_matches(target: &Path, expected: &str) -> bool {
    if !tokio::fs::try_exists(target).await.unwrap_or(false) {
        return false;
    }
    tokio::fs::read_to_string(stamp_path(target))
        .await
        .ok()
        .as_deref()
        == Some(expected)
}

/// Write `png` to `target` and record `stamp` beside it.
async fn write_icon_with_stamp(target: &Path, png: &[u8], stamp: &str) -> Result<()> {
    util::write_atomic(target, png)
        .await
        .context("saving the game icon")?;
    if let Err(e) = util::write_atomic(&stamp_path(target), stamp.as_bytes()).await {
        tracing::debug!("writing icon stamp for {}: {e:#}", target.display());
    }
    Ok(())
}

/// Convert `source` to a square PNG and write it to `target` with `stamp`.
async fn write_icon_from_source(target: &Path, source: &str, stamp: &str) -> Result<()> {
    let bytes = util::load_image_source(source).await?;
    let png = irori_core::task::spawn_blocking(move || square_png(&bytes, ICON_SIZE))
        .await
        .map_err(|e| anyhow!("icon conversion task failed: {e}"))??;
    write_icon_with_stamp(target, &png, stamp).await
}

/// The icon of the game's Windows program as a square PNG, stored once and
/// refreshed whenever the `.exe` changes on disk.
pub async fn ensure_exe_icon(game: &GameInfo) -> Option<PathBuf> {
    ensure_exe_icon_in(Paths::get(), game).await
}

/// [`ensure_exe_icon`] rooted under `paths`.
pub async fn ensure_exe_icon_in(paths: &Paths, game: &GameInfo) -> Option<PathBuf> {
    let exe = windows_program(game)?;
    let target = exe_icon_path_in(paths, game);
    let stamp = local_file_stamp("exe", &exe).await?;
    if cached_matches(&target, &stamp).await {
        return Some(target);
    }
    let exe_clone = exe.clone();
    let png = irori_core::task::spawn_blocking(move || {
        let ico = super::pe_icon::icon_of(&exe_clone)?;
        square_png(&ico, ICON_SIZE).ok()
    })
    .await
    .ok()??;
    write_icon_with_stamp(&target, &png, &stamp).await.ok()?;
    Some(target)
}

/// Extract the largest icon embedded in `exe` into a persistent square PNG
/// under `<data>/custom-icons/<hash>.png` so it can be stored in
/// `GameOverrides::art_icon` or `SideloadApp::icon_art` and displayed in the UI.
pub async fn extract_custom_exe_icon(exe: &Path) -> Result<PathBuf> {
    extract_custom_exe_icon_in(Paths::get(), exe).await
}

/// [`extract_custom_exe_icon`] rooted under `paths`.
pub async fn extract_custom_exe_icon_in(paths: &Paths, exe: &Path) -> Result<PathBuf> {
    let meta = tokio::fs::metadata(exe)
        .await
        .with_context(|| format!("reading {}", exe.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let mut hash = Md5::new();
    hash.update(exe.as_os_str().as_encoded_bytes());
    hash.update(meta.len().to_le_bytes());
    hash.update(mtime.to_le_bytes());
    let name = format!("{:x}", hash.finalize());
    let target = custom_icons_dir_in(paths).join(format!("{name}.png"));
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        return Ok(target);
    }
    let exe_owned = exe.to_path_buf();
    let png = irori_core::task::spawn_blocking(move || {
        let ico = super::pe_icon::icon_of(&exe_owned)
            .ok_or_else(|| anyhow!("No icon was found inside {}", exe_owned.display()))?;
        square_png(&ico, ICON_SIZE)
    })
    .await
    .map_err(|e| anyhow!("icon extraction task failed: {e}"))??;
    util::write_atomic(&target, &png)
        .await
        .context("saving the extracted icon")?;
    Ok(target)
}

/// Largest Steam hicolor desktop icon installed on Linux under `data_root`
/// (e.g. `~/.local/share/icons/hicolor/256x256/apps/steam_icon_<app>.png`).
pub fn steam_hicolor_icon_in(data_root: &Path, app_name: &str) -> Option<PathBuf> {
    let id = irori_core::paths::sanitize(app_name);
    if id.is_empty() {
        return None;
    }
    let hicolor = data_root.join("icons").join("hicolor");
    let filename = format!("steam_icon_{id}.png");
    for size in STEAM_HICOLOR_SIZES {
        let candidate = hicolor.join(size).join("apps").join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Bundled icon inside a GOG game's install directory (`support/icon.png` or
/// `goggame-<app_name>.ico`), when present on disk.
pub fn gog_local_icon(game: &GameInfo) -> Option<PathBuf> {
    if game.runner() != Runner::Gog {
        return None;
    }
    let dir = game.install_path()?;
    [
        dir.join("support/icon.png"),
        dir.join(format!("goggame-{}.ico", game.app_name)),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
pub fn steam_hicolor_icon(app_name: &str) -> Option<PathBuf> {
    let apps_dir = irori_core_io::host::host_applications_dir();
    let data_root = apps_dir.parent()?;
    steam_hicolor_icon_in(data_root, app_name)
}

#[cfg(not(target_os = "linux"))]
pub fn steam_hicolor_icon(_app_name: &str) -> Option<PathBuf> {
    None
}

/// Make sure the game's icon exists and return its path. Sources, in order:
/// 1. The user's explicit custom icon (`game.custom_art_icon` + `art_icon`).
/// 2. The Windows program's own icon (with `from_exe`, or for launcher clients).
/// 3. Dedicated store icons (GOG bundled files, Steam Linux hicolor icon,
///    store `art_icon`, GOG product API icon).
/// 4. Artwork fallbacks (`art_square`, `art_cover`, `art_logo`).
///
/// Reuses the cached PNG when its sibling `.source` stamp still matches, and
/// regenerates atomically whenever the selected icon source changes.
pub async fn ensure_icon(game: &GameInfo, from_exe: bool) -> Result<Option<PathBuf>> {
    ensure_icon_in(Paths::get(), game, from_exe).await
}

/// [`ensure_icon`] rooted under `paths`.
pub async fn ensure_icon_in(
    paths: &Paths,
    game: &GameInfo,
    from_exe: bool,
) -> Result<Option<PathBuf>> {
    let target = icon_path_in(paths, game);

    // 1. User's explicit custom icon always takes precedence over `.exe` and store art.
    if game.custom_art_icon
        && let Some(custom) = game
            .art_icon
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let stamp = source_stamp("custom", custom).await;
        if cached_matches(&target, &stamp).await {
            return Ok(Some(target));
        }
        match write_icon_from_source(&target, custom, &stamp).await {
            Ok(()) => return Ok(Some(target)),
            Err(e) => tracing::warn!(
                "custom icon for {} ({custom}) unusable, falling back: {e:#}",
                game.app_name
            ),
        }
    }

    // 2. Executable icon (launcher clients always use their program's icon).
    let client = super::client_of(&game.id()).is_some();
    if (from_exe || client)
        && let Some(icon) = ensure_exe_icon_in(paths, game).await
    {
        return Ok(Some(icon));
    }

    // 3. Dedicated store icons (local/in-memory first), then artwork fallbacks.
    let fast_sources = fast_icon_sources(game).await;
    if let Some(first) = fast_sources.first() {
        let stamp = source_stamp("art", first).await;
        if cached_matches(&target, &stamp).await {
            return Ok(Some(target));
        }
    }
    for source in &fast_sources {
        let stamp = source_stamp("art", source).await;
        if cached_matches(&target, &stamp).await {
            return Ok(Some(target));
        }
        match write_icon_from_source(&target, source, &stamp).await {
            Ok(()) => return Ok(Some(target)),
            Err(e) => tracing::debug!("icon source for {} skipped: {e:#}", game.app_name),
        }
    }

    // GOG product API icon: only queried if no earlier local/store icon worked,
    // and skipped when a cached `gog-api:` icon already exists on disk.
    if game.runner() == Runner::Gog {
        let existing_stamp = tokio::fs::read_to_string(stamp_path(&target)).await.ok();
        if existing_stamp
            .as_deref()
            .is_some_and(|s| s.starts_with("gog-api:"))
            && tokio::fs::try_exists(&target).await.unwrap_or(false)
        {
            return Ok(Some(target));
        }
        if let Some(url) = gog_api_icon(&game.app_name).await {
            let stamp = format!("gog-api:{url}");
            if cached_matches(&target, &stamp).await {
                return Ok(Some(target));
            }
            if let Ok(()) = write_icon_from_source(&target, &url, &stamp).await {
                return Ok(Some(target));
            }
        }
    }

    // 4. Fallback artwork (square, cover, logo).
    let fallback_sources: Vec<String> = [&game.art_square, &game.art_cover, &game.art_logo]
        .into_iter()
        .flatten()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    for source in &fallback_sources {
        let stamp = source_stamp("fallback", source).await;
        if cached_matches(&target, &stamp).await {
            return Ok(Some(target));
        }
        match write_icon_from_source(&target, source, &stamp).await {
            Ok(()) => return Ok(Some(target)),
            Err(e) => tracing::debug!("fallback icon for {} skipped: {e:#}", game.app_name),
        }
    }

    // Offline resilience: if every source failed (e.g. uncached remote URL)
    // but an older generated PNG still exists on disk, keep using it.
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        return Ok(Some(target));
    }
    Ok(None)
}

/// Delete the stored icons of a game (with their `.ico`, `.icns`, and
/// `.source` copies), if any.
pub async fn remove_icon(game: &GameInfo) {
    for png in [icon_path(game), exe_icon_path(game)] {
        for path in [
            png.with_extension("ico"),
            png.with_extension("icns"),
            stamp_path(&png),
            png,
        ] {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

async fn fast_icon_sources(game: &GameInfo) -> Vec<String> {
    let mut out = Vec::new();
    let is_gog = game.runner() == Runner::Gog;
    if is_gog && let Some(dir) = game.install_path() {
        for candidate in [
            dir.join("support/icon.png"),
            dir.join(format!("goggame-{}.ico", game.app_name)),
        ] {
            if tokio::fs::try_exists(&candidate).await.unwrap_or(false) {
                out.push(candidate.to_string_lossy().into_owned());
            }
        }
    }
    if game.runner() == Runner::Steam {
        let app_name = game.app_name.clone();
        if let Ok(Some(path)) =
            irori_core::task::spawn_blocking(move || steam_hicolor_icon(&app_name)).await
        {
            out.push(path.to_string_lossy().into_owned());
        }
    }
    if !game.custom_art_icon {
        out.extend(
            game.art_icon
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        );
    }
    out
}

#[derive(Deserialize)]
struct GogProduct {
    #[serde(default)]
    images: GogImages,
}

#[derive(Deserialize, Default)]
struct GogImages {
    icon: Option<String>,
}

async fn gog_api_icon(app_name: &str) -> Option<String> {
    let url = format!(
        "https://api.gog.com/products/{}?locale=en-US",
        util::encode_component(app_name)
    );
    let product: GogProduct = util::get_json(&url, Duration::from_secs(10)).await.ok()?;
    let icon = product.images.icon.filter(|s| !s.is_empty())?;
    Some(if icon.starts_with("//") {
        format!("https:{icon}")
    } else {
        icon
    })
}

/// Decode any supported image and fit it, centred, into a transparent
/// `size`×`size` PNG.
pub(crate) fn square_png(bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes).context("decoding image")?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err(anyhow!("empty image"));
    }
    let scaled = img.resize(size, size, imageops::FilterType::Lanczos3);
    let mut canvas = RgbaImage::new(size, size);
    let x = (size - scaled.width()) / 2;
    let y = (size - scaled.height()) / 2;
    imageops::overlay(&mut canvas, &scaled.to_rgba8(), x.into(), y.into());
    encode_png(&DynamicImage::ImageRgba8(canvas))
}

/// An Apple icon file (`.icns`) of a square PNG icon, with the 128 and 256
/// pixel sizes Finder and the Dock use, each stored as PNG.
pub fn icns(png: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory(png).context("decoding the icon")?;
    let mut body = Vec::new();
    for (kind, side) in [(b"ic07", 128), (b"ic08", 256)] {
        let data = encode_png(&img.resize_exact(side, side, imageops::FilterType::Lanczos3))?;
        body.extend_from_slice(kind);
        body.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&data);
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend(body);
    Ok(out)
}

/// A Windows icon file (`.ico`) holding one PNG picture of up to 256
/// pixels, which Windows reads since Vista.
pub fn ico(png: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory(png).context("decoding the icon")?;
    let img = if img.width() > 256 || img.height() > 256 {
        img.resize(256, 256, imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let data = encode_png(&img)?;
    // 256 is written as 0.
    let side = |n: u32| if n >= 256 { 0 } else { n as u8 };
    let mut out = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        side(img.width()),
        side(img.height()),
        0,
        0,
    ];
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend(data);
    Ok(out)
}

pub(crate) fn encode_png(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .context("encoding PNG")?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests;
