//! Artwork serialization, upload deduplication, and validated content-addressed
//! download for Library Sync (`SyncArtworkMode`).
//!
//! Public `http(s)://` URLs travel as [`SyncedArt::Url`] references. When the
//! user selects [`SyncArtworkMode::LinksAndFiles`], local image files are
//! validated (raster format + size cap), hashed with SHA-256, and uploaded
//! under the publishing computer's own `devices/<device_id>/art/<sha256>.<ext>`
//! folder so two devices never race on the same path.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use irori_core::{Paths, game::GameOverrides};
use irori_settings_schema::SyncArtworkMode;
use irori_sync::crdt::Lww;
use irori_sync::target::Target;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Maximum image file size accepted for artwork sync (16 MiB).
pub const MAX_SYNC_ART_BYTES: u64 = 16 * 1024 * 1024;

/// Allowed raster image extensions for synced local artwork files.
const ALLOWED_EXTS: [&str; 6] = ["png", "jpg", "webp", "gif", "ico", "bmp"];

/// One artwork slot in a sync file: either a public web URL or a local image
/// file copied into the sync target under `devices/<device>/art/<file>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncedArt {
    Url {
        url: String,
    },
    File {
        device: String,
        file: String,
        sha256: String,
    },
}

/// Synced local-file artwork slots for a game's `UserData::overrides`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedArtSlots {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub square: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wide: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<SyncedArt>,
}

impl SyncedArtSlots {
    pub fn is_empty(&self) -> bool {
        self.cover.is_none()
            && self.square.is_none()
            && self.wide.is_none()
            && self.background.is_none()
            && self.logo.is_none()
            && self.media.is_none()
            && self.icon.is_none()
    }
}

/// Whether `raw` is a public HTTP(S) URL.
pub fn is_web_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

/// Local folder holding artwork files downloaded via Library Sync.
pub fn sync_art_dir() -> PathBuf {
    Paths::get().data.join("sync-art")
}

/// Whether `raw` points to a file inside Irori's [`sync_art_dir`].
pub fn is_managed_sync_art(raw: &str) -> bool {
    let Some(path) = resolve_local_art_path(raw) else {
        return false;
    };
    path.starts_with(sync_art_dir())
}

/// Resolve a `file://` URL or filesystem path to a local [`PathBuf`].
pub fn resolve_local_art_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_web_url(trimmed) {
        return None;
    }
    if trimmed.starts_with("file://") {
        return reqwest::Url::parse(trimmed).ok()?.to_file_path().ok();
    }
    Some(irori_core::paths::expand_home(trimmed))
}

/// Detect a supported raster image format from file bytes. Rejects SVG, text,
/// and unrecognized binaries.
pub fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if let Ok(fmt) = image::guess_format(bytes) {
        match fmt {
            image::ImageFormat::Png => return Some("png"),
            image::ImageFormat::Jpeg => return Some("jpg"),
            image::ImageFormat::WebP => return Some("webp"),
            image::ImageFormat::Gif => return Some("gif"),
            _ => {}
        }
    }
    if bytes.get(..4) == Some(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("ico");
    }
    if bytes.get(..2) == Some(b"BM") {
        return Some("bmp");
    }
    None
}

/// Lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Whether `segment` is a safe single path component from a sync file.
pub fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 128
        && !segment.starts_with('.')
        && segment != ".."
        && !segment.contains(['/', '\\', '\0'])
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Whether `digest` is a 64-character lowercase hex SHA-256 string.
pub fn is_valid_sha256(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn allowed_ext(file: &str) -> Option<&'static str> {
    let (_, ext) = file.rsplit_once('.')?;
    let lower = ext.to_ascii_lowercase();
    ALLOWED_EXTS.into_iter().find(|&a| a == lower)
}

fn validate_local_image(path: &Path) -> Option<(String, &'static str)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SYNC_ART_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_SYNC_ART_BYTES {
        return None;
    }
    let ext = detect_image_ext(&bytes)?;
    Some((sha256_hex(&bytes), ext))
}

/// Prepare one artwork slot for publication according to `mode`, uploading
/// local files under `devices/<device_id>/art/` when `LinksAndFiles` is active.
pub async fn prepare_outgoing_art(
    raw: Option<&str>,
    mode: SyncArtworkMode,
    device_id: &str,
    target: &Target,
    uploaded: &mut BTreeSet<String>,
) -> Option<SyncedArt> {
    let raw = raw?.trim();
    if raw.is_empty() || mode == SyncArtworkMode::Off {
        return None;
    }
    if is_web_url(raw) {
        return Some(SyncedArt::Url {
            url: raw.to_string(),
        });
    }
    if mode != SyncArtworkMode::LinksAndFiles {
        return None;
    }
    prepare_outgoing_local_file(raw, device_id, target, uploaded).await
}

/// Prepare a local-file artwork slot for publication (`LinksAndFiles` only).
/// Web URLs return `None` here so `art_files` only carries file references.
pub async fn prepare_outgoing_local_file(
    raw: &str,
    device_id: &str,
    target: &Target,
    uploaded: &mut BTreeSet<String>,
) -> Option<SyncedArt> {
    if !is_safe_segment(device_id) {
        return None;
    }
    let path = resolve_local_art_path(raw)?;
    let path_check = path.clone();
    let (sha256, ext) = irori_core::task::spawn_blocking(move || validate_local_image(&path_check))
        .await
        .ok()??;
    let file = format!("{sha256}.{ext}");
    if !uploaded.contains(&file) {
        let rel = format!("devices/{device_id}/art/{file}");
        if let Err(e) = target.put_file(&rel, &path).await {
            tracing::warn!("sync art upload {rel}: {e:#}");
            return None;
        }
        uploaded.insert(file.clone());
    }
    Some(SyncedArt::File {
        device: device_id.to_string(),
        file,
        sha256,
    })
}

/// Materialize one incoming [`SyncedArt`] into a usable URL or local path on
/// this computer according to `mode`.
pub async fn materialize_incoming_art(
    art: Option<&SyncedArt>,
    mode: SyncArtworkMode,
    target: &Target,
) -> Option<String> {
    let art = art?;
    match (mode, art) {
        (SyncArtworkMode::Off, _) => None,
        (_, SyncedArt::Url { url }) => {
            let trimmed = url.trim();
            is_web_url(trimmed).then(|| trimmed.to_string())
        }
        (SyncArtworkMode::LinksOnly, SyncedArt::File { .. }) => None,
        (
            SyncArtworkMode::LinksAndFiles,
            SyncedArt::File {
                device,
                file,
                sha256,
            },
        ) => download_verified_art(device, file, sha256, target).await,
    }
}

async fn download_verified_art(
    device: &str,
    file: &str,
    sha256: &str,
    target: &Target,
) -> Option<String> {
    if !is_safe_segment(device) || !is_safe_segment(file) || !is_valid_sha256(sha256) {
        tracing::warn!("sync art: rejected unsafe remote file reference");
        return None;
    }
    let ext = allowed_ext(file)?;
    let dest = sync_art_dir().join(format!("{sha256}.{ext}"));
    let dest_check = dest.clone();
    let expected_hash = sha256.to_string();
    let cached = irori_core::task::spawn_blocking(move || {
        validate_local_image(&dest_check).is_some_and(|(h, _)| h == expected_hash)
    })
    .await
    .unwrap_or(false);
    if cached {
        return Some(dest.to_string_lossy().into_owned());
    }

    let part = sync_art_dir().join(format!("{sha256}.{ext}.{}.irori-part", std::process::id()));
    let rel = format!("devices/{device}/art/{file}");
    if let Err(e) = target.get_file(&rel, &part).await {
        tracing::warn!("sync art download {rel}: {e:#}");
        if let Err(rm) = tokio::fs::remove_file(&part).await
            && rm.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("sync art cleanup {}: {rm}", part.display());
        }
        return None;
    }

    let expected = sha256.to_string();
    let part_check = part.clone();
    let dest_final = dest.clone();
    let verified = irori_core::task::spawn_blocking(move || -> Option<PathBuf> {
        let ok = validate_local_image(&part_check).is_some_and(|(h, _)| h == expected);
        if !ok {
            if let Err(e) = std::fs::remove_file(&part_check)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("sync art cleanup {}: {e}", part_check.display());
            }
            return None;
        }
        if let Err(e) = std::fs::rename(&part_check, &dest_final) {
            tracing::warn!("sync art rename {}: {e}", dest_final.display());
            if let Err(rm) = std::fs::remove_file(&part_check)
                && rm.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("sync art cleanup {}: {rm}", part_check.display());
            }
            return None;
        }
        Some(dest_final)
    })
    .await
    .ok()??;
    Some(verified.to_string_lossy().into_owned())
}

async fn prepare_override_slot(
    raw: Option<&str>,
    existing: Option<&SyncedArt>,
    device_id: &str,
    target: &Target,
    uploaded: &mut BTreeSet<String>,
) -> Option<SyncedArt> {
    let raw = raw?.trim();
    if raw.is_empty() || is_web_url(raw) {
        return None;
    }
    let path = resolve_local_art_path(raw)?;
    let path_check = path.clone();
    let (sha256, ext) = irori_core::task::spawn_blocking(move || validate_local_image(&path_check))
        .await
        .ok()??;
    if let Some(
        prev @ SyncedArt::File {
            sha256: prev_hash, ..
        },
    ) = existing
        && *prev_hash == sha256
    {
        return Some(prev.clone());
    }
    if !is_safe_segment(device_id) {
        return None;
    }
    let file = format!("{sha256}.{ext}");
    if !uploaded.contains(&file) {
        let rel = format!("devices/{device_id}/art/{file}");
        if let Err(e) = target.put_file(&rel, &path).await {
            tracing::warn!("sync art upload {rel}: {e:#}");
            return None;
        }
        uploaded.insert(file.clone());
    }
    Some(SyncedArt::File {
        device: device_id.to_string(),
        file,
        sha256,
    })
}

/// Build the `art_files` register map from local `UserData::overrides` when
/// `SyncArtworkMode::LinksAndFiles` is active, reusing existing file references
/// when the content hash matches to avoid ping-pong re-uploads.
pub async fn prepare_outgoing_override_art_files(
    overrides: &BTreeMap<String, GameOverrides>,
    existing: &Lww<String, Option<SyncedArtSlots>>,
    device_id: &str,
    target: &Target,
    uploaded: &mut BTreeSet<String>,
) -> BTreeMap<String, Option<SyncedArtSlots>> {
    let mut out = BTreeMap::new();
    for (key, o) in overrides {
        let prev = existing.get(key).and_then(|r| r.value.as_ref());
        let slots = SyncedArtSlots {
            cover: prepare_override_slot(
                o.art_cover.as_deref(),
                prev.and_then(|p| p.cover.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            square: prepare_override_slot(
                o.art_square.as_deref(),
                prev.and_then(|p| p.square.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            wide: prepare_override_slot(
                o.art_wide.as_deref(),
                prev.and_then(|p| p.wide.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            background: prepare_override_slot(
                o.art_background.as_deref(),
                prev.and_then(|p| p.background.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            logo: prepare_override_slot(
                o.art_logo.as_deref(),
                prev.and_then(|p| p.logo.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            media: prepare_override_slot(
                o.art_media.as_deref(),
                prev.and_then(|p| p.media.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
            icon: prepare_override_slot(
                o.art_icon.as_deref(),
                prev.and_then(|p| p.icon.as_ref()),
                device_id,
                target,
                uploaded,
            )
            .await,
        };
        if !slots.is_empty() {
            out.insert(key.clone(), Some(slots));
        }
    }
    out
}

/// Materialize synced local-file artwork references from `regs` into local
/// `<data>/sync-art/` paths for every game key in `regs`.
pub async fn materialize_override_art_files(
    regs: &Lww<String, Option<SyncedArtSlots>>,
    target: &Target,
) -> BTreeMap<String, [Option<String>; 7]> {
    let mut out = BTreeMap::new();
    for (key, reg) in regs {
        let Some(slots) = &reg.value else {
            out.insert(key.clone(), Default::default());
            continue;
        };
        let resolved = [
            materialize_incoming_art(slots.cover.as_ref(), SyncArtworkMode::LinksAndFiles, target)
                .await,
            materialize_incoming_art(
                slots.square.as_ref(),
                SyncArtworkMode::LinksAndFiles,
                target,
            )
            .await,
            materialize_incoming_art(slots.wide.as_ref(), SyncArtworkMode::LinksAndFiles, target)
                .await,
            materialize_incoming_art(
                slots.background.as_ref(),
                SyncArtworkMode::LinksAndFiles,
                target,
            )
            .await,
            materialize_incoming_art(slots.logo.as_ref(), SyncArtworkMode::LinksAndFiles, target)
                .await,
            materialize_incoming_art(slots.media.as_ref(), SyncArtworkMode::LinksAndFiles, target)
                .await,
            materialize_incoming_art(slots.icon.as_ref(), SyncArtworkMode::LinksAndFiles, target)
                .await,
        ];
        out.insert(key.clone(), resolved);
    }
    out
}

/// Apply materialized `sync-art/` paths onto `overrides` without overwriting
/// public web URLs or user-chosen local files outside `sync-art/`. Returns the
/// number of slots changed.
pub fn apply_materialized_override_art(
    overrides: &mut BTreeMap<String, GameOverrides>,
    materialized: &BTreeMap<String, [Option<String>; 7]>,
) -> usize {
    let mut changed = 0;
    for (key, slots) in materialized {
        let mut o = overrides.get(key).cloned().unwrap_or_default();
        let targets = [
            &mut o.art_cover,
            &mut o.art_square,
            &mut o.art_wide,
            &mut o.art_background,
            &mut o.art_logo,
            &mut o.art_media,
            &mut o.art_icon,
        ];
        for (slot, incoming) in targets.into_iter().zip(slots.iter()) {
            match incoming {
                Some(path) => {
                    if slot.as_deref().is_some_and(is_web_url) {
                        continue;
                    }
                    if slot.as_deref() != Some(path.as_str()) {
                        *slot = Some(path.clone());
                        changed += 1;
                    }
                }
                None => {
                    if slot.as_deref().is_some_and(is_managed_sync_art) {
                        *slot = None;
                        changed += 1;
                    }
                }
            }
        }
        if o.is_empty() {
            overrides.remove(key);
        } else {
            overrides.insert(key.clone(), o);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        // Minimal valid 1x1 PNG.
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn detects_raster_formats_and_rejects_svg_or_text() {
        assert_eq!(detect_image_ext(&tiny_png()), Some("png"));
        assert_eq!(
            detect_image_ext(&[0x00, 0x00, 0x01, 0x00, 1, 0]),
            Some("ico")
        );
        assert_eq!(detect_image_ext(b"BM\x00\x00"), Some("bmp"));
        assert_eq!(
            detect_image_ext(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            None
        );
        assert_eq!(detect_image_ext(b"plain text"), None);
    }

    #[test]
    fn validates_segments_and_sha256_strictly() {
        assert!(is_safe_segment("dev123"));
        assert!(is_safe_segment("abc123.png"));
        assert!(!is_safe_segment(".."));
        assert!(!is_safe_segment(".hidden"));
        assert!(!is_safe_segment("a/b"));
        assert!(!is_safe_segment(r"a\b"));
        let digest = sha256_hex(b"hello");
        assert!(is_valid_sha256(&digest));
        assert!(!is_valid_sha256("not-a-hash"));
        assert!(!is_valid_sha256(&digest.to_uppercase()));
    }
}
