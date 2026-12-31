//! Game manual discovery, strict file safety validation, CP437/UTF-8 text
//! decoding, and off-UI-thread preparation for retro and PC games.
//!
//! Sources are ranked deterministically and deduplicated by canonical path:
//! 1. User custom override (`GameOverrides::manual_path`)
//! 2. Store/collection manual (`ExtraInfo::manual_path`, e.g. eXo `<ManualPath>`)
//! 3. ScreenScraper cached PDF (`ScreenScraperEntry::manual`)
//! 4. Downloaded GOG goodies folder (`<extras_path>/<sanitized_title>/`)
//! 5. Local install folder or isolated ROM sidecar (`<rom_stem>.pdf`, `manuals/`)

mod scan;

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Runner};

use crate::MetadataService;

/// Maximum manual file size accepted (256 MiB).
pub const MAX_MANUAL_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum raster image manual file size (32 MiB).
pub const MAX_IMAGE_MANUAL_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum plain-text manual size opened inside the in-app reader (2 MiB).
pub const MAX_INAPP_TEXT_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum manuals reported for a single game.
pub const MAX_MANUALS: usize = 24;

/// Where a manual file was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManualSource {
    Custom,
    Exo,
    ScreenScraper,
    GogExtras,
    RomSidecar,
    GameFolder,
}

/// Safe manual document category determined by strict allowlist validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManualKind {
    Pdf,
    Text,
    Image,
    Document,
}

impl ManualKind {
    /// Short uppercase format badge shown in the manuals modal.
    pub fn format_badge(self, path: &Path) -> &'static str {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("pdf") => "PDF",
            Some("txt") => "TXT",
            Some("md") => "MD",
            Some("nfo") => "NFO",
            Some("diz") => "DIZ",
            Some("png") => "PNG",
            Some("jpg" | "jpeg") => "JPG",
            Some("webp") => "WEBP",
            Some("gif") => "GIF",
            Some("bmp") => "BMP",
            Some("html" | "htm") => "HTML",
            Some("rtf") => "RTF",
            Some("epub") => "EPUB",
            Some("djvu") => "DJVU",
            _ => match self {
                Self::Pdf => "PDF",
                Self::Text => "TXT",
                Self::Image => "IMG",
                Self::Document => "DOC",
            },
        }
    }
}

/// A validated local manual file ready to display or open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualEntry {
    pub path: PathBuf,
    pub display_name: String,
    pub source: ManualSource,
    pub kind: ManualKind,
    pub size_bytes: u64,
}

/// Complete manual discovery result for one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManualDiscovery {
    pub entries: Vec<ManualEntry>,
    /// Set when the user configured a custom manual path that no longer exists
    /// or fails validation on disk, so the UI can offer Replace / Clear.
    pub missing_custom: Option<PathBuf>,
}

/// Decoded plain-text manual content for the lightweight in-app reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualTextContent {
    pub text: String,
    pub truncated: bool,
}

/// Pure string-only check for whether `path` has an allowed manual extension.
/// Safe to call on the UI thread (zero filesystem I/O).
pub fn is_supported_manual_ext(path: &Path) -> bool {
    classify_ext(path).is_some()
}

pub(super) fn classify_ext(path: &Path) -> Option<ManualKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => Some(ManualKind::Pdf),
        "txt" | "md" | "nfo" | "diz" => Some(ManualKind::Text),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Some(ManualKind::Image),
        "html" | "htm" | "rtf" | "epub" | "djvu" => Some(ManualKind::Document),
        _ => None,
    }
}

pub(super) fn display_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Reject common binary executable or script magic headers without inspecting
/// Unix `+x` permission bits (which are always set on NTFS/exFAT drives).
fn has_executable_magic(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"MZ") || bytes.starts_with(b"#!") {
        return true;
    }
    if let Some(&head) = bytes.first_chunk::<4>()
        && matches!(
            head,
            [0x7f, b'E', b'L', b'F']
                | [0xfe, 0xed, 0xfa, 0xce]
                | [0xce, 0xfa, 0xed, 0xfe]
                | [0xfe, 0xed, 0xfa, 0xcf]
                | [0xcf, 0xfa, 0xed, 0xfe]
                | [0xca, 0xfe, 0xba, 0xbe]
        )
    {
        return true;
    }
    false
}

/// Ensure the canonical target of a manual path also has a supported extension
/// matching the link's [`ManualKind`], blocking symlink bypasses to
/// extensionless files (e.g. `/etc/passwd`), disallowed types, or cross-kind
/// targets.
pub(super) fn verify_canonical_kind(canonical: &Path, expected: ManualKind) -> Result<()> {
    let canon_kind = classify_ext(canonical).ok_or_else(|| {
        anyhow::anyhow!(
            "Symlink target has missing or unsupported manual format: {}",
            canonical.display()
        )
    })?;
    if canon_kind != expected {
        bail!(
            "Symlink target format does not match manual link: {}",
            canonical.display()
        );
    }
    Ok(())
}

/// Validate `path` as a safe, readable local manual file.
/// Resolves symlinks, enforces the extension allowlist on both the link and
/// canonical target, rejects directories/special files/executables, and checks
/// PDF/image magic headers.
pub(crate) fn validate_manual_path(path: &Path) -> Result<(PathBuf, ManualKind, u64)> {
    if !path.is_absolute() {
        bail!("Manual path must be absolute");
    }
    if path.to_string_lossy().contains('\0') {
        bail!("Manual path contains invalid NUL byte");
    }
    let kind = classify_ext(path)
        .ok_or_else(|| anyhow::anyhow!("Unsupported manual file format: {}", path.display()))?;
    let canonical = std::fs::canonicalize(path)
        .with_context(|| format!("manual file not accessible: {}", path.display()))?;
    verify_canonical_kind(&canonical, kind)?;
    let meta = std::fs::metadata(&canonical)
        .with_context(|| format!("reading metadata of {}", canonical.display()))?;
    if !meta.is_file() {
        bail!("Manual path is not a regular file: {}", canonical.display());
    }
    let size = meta.len();
    if size == 0 {
        bail!("Manual file is empty: {}", canonical.display());
    }
    let max_size = match kind {
        ManualKind::Image => MAX_IMAGE_MANUAL_BYTES,
        _ => MAX_MANUAL_BYTES,
    };
    if size > max_size {
        bail!("Manual file exceeds size limit: {}", canonical.display());
    }
    let mut file = File::open(&canonical)
        .with_context(|| format!("opening manual file {}", canonical.display()))?;
    let mut header = vec![0u8; 1024];
    let n = file
        .read(&mut header)
        .with_context(|| format!("reading header of {}", canonical.display()))?;
    header.truncate(n);
    if has_executable_magic(&header) {
        bail!(
            "Refusing to open executable file disguised as manual: {}",
            canonical.display()
        );
    }
    match kind {
        ManualKind::Pdf => {
            if !header.windows(5).any(|w| w == b"%PDF-") {
                bail!("File is not a valid PDF document: {}", canonical.display());
            }
        }
        ManualKind::Image => {
            image::guess_format(&header)
                .with_context(|| format!("invalid image manual: {}", canonical.display()))?;
        }
        ManualKind::Text | ManualKind::Document => {}
    }
    Ok((canonical, kind, size))
}

/// CP437 high-byte mapping (`0x80..=0xFF`) for classic DOS `.TXT`/`.NFO`/`.DIZ` manuals.
const CP437_HIGH: &str = "\
\u{00C7}\u{00FC}\u{00E9}\u{00E2}\u{00E4}\u{00E0}\u{00E5}\u{00E7}\
\u{00EA}\u{00EB}\u{00E8}\u{00EF}\u{00EE}\u{00EC}\u{00C4}\u{00C5}\
\u{00C9}\u{00E6}\u{00C6}\u{00F4}\u{00F6}\u{00F2}\u{00FB}\u{00F9}\
\u{00FF}\u{00D6}\u{00DC}\u{00A2}\u{00A3}\u{00A5}\u{20A7}\u{0192}\
\u{00E1}\u{00ED}\u{00F3}\u{00FA}\u{00F1}\u{00D1}\u{00AA}\u{00BA}\
\u{00BF}\u{2310}\u{00AC}\u{00BD}\u{00BC}\u{00A1}\u{00AB}\u{00BB}\
\u{2591}\u{2592}\u{2593}\u{2502}\u{2524}\u{2561}\u{2562}\u{2556}\
\u{2555}\u{2563}\u{2551}\u{2557}\u{255D}\u{255C}\u{255B}\u{2510}\
\u{2514}\u{2534}\u{252C}\u{251C}\u{2500}\u{253C}\u{255E}\u{255F}\
\u{255A}\u{2554}\u{2569}\u{2566}\u{2560}\u{2550}\u{256C}\u{2567}\
\u{2568}\u{2564}\u{2565}\u{2559}\u{2558}\u{2552}\u{2553}\u{256B}\
\u{256A}\u{2518}\u{250C}\u{2588}\u{2584}\u{258C}\u{2590}\u{2580}\
\u{03B1}\u{00DF}\u{0393}\u{03C0}\u{03A3}\u{03C3}\u{00B5}\u{03C4}\
\u{03A6}\u{0398}\u{03A9}\u{03B4}\u{221E}\u{03C6}\u{03B5}\u{2229}\
\u{2261}\u{00B1}\u{2265}\u{2264}\u{2320}\u{2321}\u{00F7}\u{2248}\
\u{00B0}\u{2219}\u{00B7}\u{221A}\u{207F}\u{00B2}\u{25A0}\u{00A0}";

/// Decode plain-text manual bytes as UTF-8, falling back to CP437 for classic
/// DOS `.TXT`/`.NFO`/`.DIZ` files. Strips UTF-8 BOM and normalizes CRLF.
pub(crate) fn decode_manual_text_bytes(bytes: &[u8]) -> String {
    let raw = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(raw) {
        Ok(utf8) => utf8.replace("\r\n", "\n"),
        Err(_) => {
            let mut out = String::with_capacity(raw.len());
            let mut idx = 0;
            while let Some(&b) = raw.get(idx) {
                if b == b'\r' && raw.get(idx + 1) == Some(&b'\n') {
                    out.push('\n');
                    idx += 2;
                    continue;
                }
                if b < 0x80 {
                    out.push(b as char);
                } else if let Some(ch) = CP437_HIGH.chars().nth((b - 0x80) as usize) {
                    out.push(ch);
                }
                idx += 1;
            }
            out
        }
    }
}

impl MetadataService {
    /// Discover all local manuals for `id` off the UI thread.
    pub async fn discover_manuals(
        &self,
        id: &GameId,
        extra_manual: Option<String>,
    ) -> ManualDiscovery {
        let Some(game) = self.game(id) else {
            return ManualDiscovery::default();
        };
        let custom = self
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .and_then(|o| o.manual_path.clone());
        let ss = self.screenscraper_manual_for(id);
        let extras_root = (game.runner() == Runner::Gog)
            .then(|| self.settings.app().extras_path.clone())
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        self.spawn_blocking(move || {
            scan::discover_manuals_sync(
                &game,
                custom.as_deref(),
                extra_manual.as_deref(),
                ss.as_deref(),
                extras_root.as_deref(),
            )
        })
        .await
        .unwrap_or_default()
    }

    /// Validate a user-chosen manual file off the UI thread before saving it.
    pub async fn validate_custom_manual(&self, path: PathBuf) -> Result<ManualEntry> {
        self.spawn_blocking(move || {
            let (canonical, kind, size_bytes) = validate_manual_path(&path)?;
            Ok(ManualEntry {
                display_name: display_name_of(&path),
                path: canonical,
                source: ManualSource::Custom,
                kind,
                size_bytes,
            })
        })
        .await
        .map_err(anyhow::Error::from)?
    }

    /// Read a validated plain-text manual off the UI thread.
    pub async fn read_manual_text(&self, path: PathBuf) -> Result<ManualTextContent> {
        self.spawn_blocking(move || scan::read_manual_text_sync(&path))
            .await
            .map_err(anyhow::Error::from)?
    }

    /// Find validated sibling scanned image pages off the UI thread.
    pub async fn manual_image_siblings(&self, path: PathBuf) -> Vec<PathBuf> {
        self.spawn_blocking(move || scan::manual_image_siblings_sync(&path))
            .await
            .unwrap_or_default()
    }

    /// Re-validate `path` off the UI thread and return the canonical safe path
    /// ready to pass to `open::that_detached` on a blocking thread.
    pub async fn validate_manual_for_open(&self, path: PathBuf) -> Result<PathBuf> {
        self.spawn_blocking(move || {
            let (canonical, _, _) = validate_manual_path(&path)?;
            Ok(canonical)
        })
        .await
        .map_err(anyhow::Error::from)?
    }
}

#[cfg(test)]
mod tests;
