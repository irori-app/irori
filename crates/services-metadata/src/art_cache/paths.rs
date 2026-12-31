//! Path helpers, bucket sizing, URL normalization, and disk cleanup for the
//! on-disk art cache (`<cache>/images/{orig,thumbs}`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use irori_core::Paths;
pub(crate) use irori_core_io::json_store::write_atomic_path as write_atomic;
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use super::ambient::AmbientBlur;

/// Unread legacy ambient backdrop suffixes from earlier cache versions.
pub(crate) const LEGACY_AMBIENT_SUFFIXES: &[&str] = &[
    "ambient",
    "ambient2",
    "ambient3",
    "ambient4",
    "ambient5",
    "ambient6",
    "ambient6-soft",
    "ambient7",
    "ambient7-soft",
    "ambient8-soft",
    "ambient9-soft",
];

/// Whether `name` in `<cache>/images/thumbs` is an unread legacy ambient file.
pub(crate) fn is_legacy_ambient_file(name: &str) -> bool {
    let Some(stem) = name
        .strip_suffix(".jpg")
        .or_else(|| name.strip_suffix(".rgb"))
    else {
        return false;
    };
    stem.split_once('-').is_some_and(|(digest, suffix)| {
        digest.len() == 24
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && LEGACY_AMBIENT_SUFFIXES.contains(&suffix)
    })
}

/// Thumbnail widths in physical pixels. Requests round up to the next bucket so
/// small window resizes reuse files.
pub const BUCKETS: [u32; 10] = [160, 240, 320, 480, 720, 960, 1280, 1920, 2560, 3840];

/// Square side length used for fitted Linux desktop notification thumbnails.
pub const NOTIFICATION_FIT_SIZE: u32 = 96;

/// Maximum local `.svg` icon size allowed for direct vector passthrough (512 KiB).
pub const MAX_LOCAL_SVG_BYTES: u64 = 512 * 1024;

const LEGACY_STEAM_ASSETS_PREFIX: &str =
    "https://shared.cloudflare.steamstatic.com/store_item_assets/";
const DIRECT_STEAM_ASSETS_PREFIX: &str = "https://shared.steamstatic.com/store_item_assets/";

/// Round `width` up to the next cached physical-pixel bucket.
pub fn bucket(width: u32) -> u32 {
    BUCKETS
        .iter()
        .copied()
        .find(|b| *b >= width)
        .unwrap_or(*BUCKETS.last().unwrap_or(&3840))
}

/// Stable 24-hex digest identifying one art URL or local path on disk.
pub fn digest(url: &str) -> String {
    irori_core::paths::art_digest(url)
}

/// Height over width of a `width` x `height` picture; `None` for empty dimensions.
pub fn aspect_of(width: u32, height: u32) -> Option<f32> {
    (width > 0 && height > 0).then(|| height as f32 / width as f32)
}

/// Minimum physical thumbnail width needed so an image with `aspect`
/// (`height / width`) fills a `box_w x box_h` container under `ObjectFit::Cover`
/// without upscaling either axis, clamped to the largest supported bucket.
pub fn cover_required_width(box_w: u32, box_h: u32, aspect: f32) -> u32 {
    let max_bucket = *BUCKETS.last().unwrap_or(&3840);
    if !aspect.is_finite() || aspect <= 0.0 || box_h == 0 {
        return box_w.min(max_bucket);
    }
    let by_height = (box_h as f32 / aspect).ceil();
    let by_height = if by_height.is_finite() && by_height > 0.0 {
        by_height.min(max_bucket as f32) as u32
    } else {
        0
    };
    box_w.max(by_height).min(max_bucket)
}

/// Rewrite legacy Steam CDN asset URLs that now return a slow HTTP 301
/// redirect to `shared.steamstatic.com`, while callers keep the original URL
/// as the on-disk cache key so previously cached files remain valid.
pub fn download_url(url: &str) -> Cow<'_, str> {
    match url.strip_prefix(LEGACY_STEAM_ASSETS_PREFIX) {
        Some(rest) => Cow::Owned(format!("{DIRECT_STEAM_ASSETS_PREFIX}{rest}")),
        None => Cow::Borrowed(url),
    }
}

/// Bounded in-memory cache of `xdg-icon:<name>` -> resolved local file path so
/// repeated cover/icon probes avoid redundant XDG directory traversals.
const MAX_XDG_ICON_CACHE: usize = 512;

static XDG_ICON_CACHE: Lazy<Mutex<HashMap<String, Option<PathBuf>>>> = Lazy::new(Default::default);

/// Blocking resolution of `xdg-icon:<name>` with bounded caching. Must only be
/// invoked from a `spawn_blocking` worker thread.
pub(crate) fn resolve_local_path_blocking(url: &str) -> Option<PathBuf> {
    if let Some(name) = url
        .trim()
        .strip_prefix(irori_core_io::desktop_apps::XDG_ICON_PREFIX)
    {
        if let Some(hit) = XDG_ICON_CACHE.lock().get(name).cloned() {
            return hit;
        }
        let resolved = irori_core_io::desktop_apps::resolve_xdg_icon(name);
        let mut cache = XDG_ICON_CACHE.lock();
        if cache.len() >= MAX_XDG_ICON_CACHE {
            cache.clear();
        }
        cache.insert(name.to_string(), resolved.clone());
        return resolved;
    }
    local_path(url)
}

/// Async local path resolution supporting `file://`, absolute paths, and
/// `xdg-icon:<name>` (resolved off Tokio async workers via `spawn_blocking`
/// with a bounded in-memory cache).
pub(crate) async fn resolve_local_path(url: &str) -> Option<PathBuf> {
    if let Some(name) = url
        .trim()
        .strip_prefix(irori_core_io::desktop_apps::XDG_ICON_PREFIX)
    {
        if let Some(hit) = XDG_ICON_CACHE.lock().get(name).cloned() {
            return hit;
        }
        let key = name.to_string();
        let resolved = irori_core::task::spawn_blocking(move || {
            irori_core_io::desktop_apps::resolve_xdg_icon(&key)
        })
        .await
        .ok()
        .flatten();
        let mut cache = XDG_ICON_CACHE.lock();
        if cache.len() >= MAX_XDG_ICON_CACHE {
            cache.clear();
        }
        cache.insert(name.to_string(), resolved.clone());
        return resolved;
    }
    local_path(url)
}

/// A local file referenced by a URL-ish string, if it is one.
pub(crate) fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(p) = url.strip_prefix("file://") {
        return Some(PathBuf::from(p));
    }
    let path = Path::new(url);
    path.is_absolute().then(|| path.to_path_buf())
}

/// On-disk path of the downloaded original for `url`.
pub(crate) fn original_path(url: &str) -> PathBuf {
    Paths::get().art_original(url)
}

/// On-disk path of the cached thumbnail for `url` at `width` (already bucketed).
pub fn thumb_path(url: &str, width: u32, alpha: bool) -> PathBuf {
    let ext = if alpha { "png" } else { "jpg" };
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-{width}.{ext}", digest(url)))
}

/// On-disk path of the validated transparent physical-media cutout for `url`.
pub fn physical_thumb_path(url: &str, width: u32) -> PathBuf {
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-physical-{width}.png", digest(url)))
}

/// On-disk `(backdrop_jpg, palette_rgb)` paths for `url`'s ambient backdrop at `blur`.
pub fn ambient_paths(url: &str, blur: AmbientBlur) -> (PathBuf, PathBuf) {
    let dir = Paths::get().images_dir().join("thumbs");
    let name = format!("{}-{}", digest(url), blur.cache_suffix());
    (
        dir.join(format!("{name}.jpg")),
        dir.join(format!("{name}.rgb")),
    )
}

/// Path of the fitted square PNG derived from `thumb`, if `thumb` has a UTF-8 stem.
pub(crate) fn fitted_path(thumb: &Path, size: u32) -> Option<PathBuf> {
    let stem = thumb.file_stem().and_then(|s| s.to_str())?;
    Some(thumb.with_file_name(format!("{stem}-notify{size}.png")))
}

/// Every file the art cache may keep for `url`.
fn cached_files(url: &str) -> Vec<PathBuf> {
    let key_digest = digest(url);
    let dir = Paths::get().images_dir().join("thumbs");
    let current_suffixes = [
        AmbientBlur::Standard.cache_suffix(),
        AmbientBlur::Soft.cache_suffix(),
        AmbientBlur::Sharp.cache_suffix(),
    ];
    let mut files = Vec::with_capacity(
        1 + (current_suffixes.len() + LEGACY_AMBIENT_SUFFIXES.len()) * 2 + BUCKETS.len() * 4,
    );
    files.push(original_path(url));
    for suffix in current_suffixes
        .into_iter()
        .chain(LEGACY_AMBIENT_SUFFIXES.iter().copied())
    {
        files.push(dir.join(format!("{key_digest}-{suffix}.jpg")));
        files.push(dir.join(format!("{key_digest}-{suffix}.rgb")));
    }
    for width in BUCKETS {
        let thumb = thumb_path(url, width, false);
        if let Some(fitted) = fitted_path(&thumb, NOTIFICATION_FIT_SIZE) {
            files.push(fitted);
        }
        files.push(thumb);
        files.push(thumb_path(url, width, true));
        files.push(physical_thumb_path(url, width));
    }
    files
}

/// Remove every cached original, thumbnail, cutout, notification PNG, and
/// ambient file for `urls`, logging any I/O error other than `NotFound`.
pub fn forget_files(urls: &[String]) {
    for url in urls {
        if url.is_empty() {
            continue;
        }
        for file in cached_files(url) {
            if let Err(err) = std::fs::remove_file(&file)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!("removing cached art {}: {err}", file.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolve_local_path_handles_file_abs_and_xdg_icon() {
        assert_eq!(
            resolve_local_path("file:///tmp/cover.png").await,
            Some(PathBuf::from("/tmp/cover.png"))
        );
        assert_eq!(
            resolve_local_path("/tmp/abs.png").await,
            Some(PathBuf::from("/tmp/abs.png"))
        );
        assert_eq!(resolve_local_path("https://example.com/a.png").await, None);
        // Nonexistent xdg-icon resolves cleanly to None and populates the cache.
        let key = "xdg-icon:irori-nonexistent-test-icon-1311";
        assert_eq!(resolve_local_path(key).await, None);
        assert!(
            XDG_ICON_CACHE
                .lock()
                .contains_key("irori-nonexistent-test-icon-1311")
        );
    }
}
