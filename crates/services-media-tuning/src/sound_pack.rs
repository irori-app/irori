//! Custom Big Picture UI navigation sound pack file resolver and pre-scaled
//! WAV gain cache.
//!
//! Scans a pack's `sounds/` directory (or standalone AudioLoader folder) for
//! `.wav` files matching candidate cue names, cached by `(folder_path, mtime)`
//! so repeated UI navigation incurs zero directory scans, and writes
//! pre-scaled PCM WAV files into isolated cache roots for installed packs
//! (`<cache>/bigpicture-sounds/scaled/<pack_id>/`) and trial packs
//! (`<cache>/pack-trials/<trial_id>/scaled-sounds/`).

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use sha2::{Digest as _, Sha256};

/// Maximum PCM WAV payload read for a sound pack file (2 MiB, matching intro cap).
pub const MAX_SOUND_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_RIFF_CHUNKS: usize = 64;

struct CachedPack {
    dir: PathBuf,
    mtime: Option<SystemTime>,
    files: HashMap<String, PathBuf>,
}

type InvalidateHook = Arc<dyn Fn() + Send + Sync>;

static PACK_CACHE: Lazy<Mutex<Option<CachedPack>>> = Lazy::new(|| Mutex::new(None));
static INVALIDATE_HOOKS: Lazy<Mutex<Vec<InvalidateHook>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// Cache directory target separating installed packs from trial sessions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SoundCacheTarget {
    /// `<cache>/bigpicture-sounds/scaled/<pack_id>/`
    InstalledPack(String),
    /// `<cache>/pack-trials/<trial_id>/scaled-sounds/`
    TrialPack(String),
    /// `<cache>/bigpicture-sounds/scaled/custom/`
    CustomFolder,
}

impl SoundCacheTarget {
    /// Resolve the cache directory strictly inside `cache_root`.
    pub fn dir_under(&self, cache_root: &Path) -> Result<PathBuf> {
        match self {
            Self::InstalledPack(id) => {
                validate_cache_segment(id, "pack_id")?;
                Ok(cache_root.join("bigpicture-sounds").join("scaled").join(id))
            }
            Self::TrialPack(id) => {
                validate_cache_segment(id, "trial_id")?;
                Ok(cache_root
                    .join("pack-trials")
                    .join(id)
                    .join("scaled-sounds"))
            }
            Self::CustomFolder => Ok(cache_root
                .join("bigpicture-sounds")
                .join("scaled")
                .join("custom")),
        }
    }
}

fn validate_cache_segment(seg: &str, label: &str) -> Result<()> {
    if seg.is_empty()
        || seg.len() > 96
        || seg.starts_with('.')
        || seg.contains("..")
        || seg.contains('/')
        || seg.contains('\\')
        || !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        bail!("invalid sound cache {label}: `{seg}`");
    }
    Ok(())
}

fn scan_wav_files(dir: &Path) -> HashMap<String, PathBuf> {
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        return HashMap::new();
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return HashMap::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".wav") {
            map.insert(lower, path);
        }
    }
    map
}

/// Resolve the sounds folder for a declarative pack (`<pack_dir>/sounds` when
/// it is a non-symlink directory, falling back to `pack_dir` for standalone
/// custom sound folders).
pub fn resolve_pack_sound_dir(pack_dir: &Path) -> PathBuf {
    let sounds_sub = pack_dir.join("sounds");
    if let Ok(meta) = std::fs::symlink_metadata(&sounds_sub)
        && !meta.file_type().is_symlink()
        && meta.file_type().is_dir()
    {
        return sounds_sub;
    }
    pack_dir.to_path_buf()
}

/// Resolve the first matching `.wav` filename from `candidates` inside `dir`,
/// caching directory contents by `(dir, mtime)`.
pub fn resolve_sound_pack_cue(dir: &Path, candidates: &[&str]) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(dir).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return None;
    }
    let mtime = meta.modified().ok();
    let mut guard = PACK_CACHE.lock();
    let needs_scan = match guard.as_ref() {
        Some(cached) => cached.dir != dir || cached.mtime != mtime,
        None => true,
    };
    if needs_scan {
        *guard = Some(CachedPack {
            dir: dir.to_path_buf(),
            mtime,
            files: scan_wav_files(dir),
        });
    }
    let files = &guard.as_ref()?.files;
    candidates.iter().find_map(|name| files.get(*name).cloned())
}

/// Read a non-symlink sound file bounded to `max_bytes`.
pub fn read_bounded_sound_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    let meta =
        std::fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!(
            "sound path is a symlink or not a regular file: {}",
            path.display()
        );
    }
    let cap = max_bytes.min(MAX_SOUND_FILE_BYTES);
    if meta.len() > cap as u64 {
        bail!(
            "sound file {} is {} bytes, exceeding {} byte limit",
            path.display(),
            meta.len(),
            cap
        );
    }
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut out = Vec::with_capacity((meta.len() as usize).min(cap));
    let read_limit = (cap as u64).saturating_add(1);
    file.take(read_limit)
        .read_to_end(&mut out)
        .with_context(|| format!("read {}", path.display()))?;
    if out.len() > cap {
        bail!(
            "sound file {} grew past {} byte limit while reading",
            path.display(),
            cap
        );
    }
    Ok(out)
}

/// Scale uncompressed 8-, 16-, or 24-bit PCM samples inside a RIFF/WAVE buffer
/// by `gain` (`0.0..=1.0`), preserving headers and non-`data` chunks.
pub fn scale_pcm_wav_bytes(wav: &[u8], gain: f32) -> Result<Vec<u8>> {
    if wav.len() < 44 || wav.get(0..4) != Some(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        bail!("invalid RIFF/WAVE buffer");
    }
    let g = gain.clamp(0.0, 1.0);
    let mut offset = 12usize;
    let mut chunks_seen = 0usize;
    let mut bits_per_sample: Option<u16> = None;
    let mut data_span: Option<(usize, usize)> = None;

    while offset < wav.len() {
        chunks_seen += 1;
        if chunks_seen > MAX_RIFF_CHUNKS {
            bail!("WAV chunk count exceeds {MAX_RIFF_CHUNKS}");
        }
        let Some(chunk_id) = wav.get(offset..offset.saturating_add(4)) else {
            bail!("truncated WAV chunk header at {offset}");
        };
        let chunk_len = read_u32_le(wav, offset.saturating_add(4))? as usize;
        let payload_start = offset.saturating_add(8);
        let Some(payload_end) = payload_start.checked_add(chunk_len) else {
            bail!("WAV chunk length overflow at {offset}");
        };
        if payload_end > wav.len() {
            bail!("WAV chunk extends past EOF");
        }
        if chunk_id == b"fmt " {
            let payload = wav.get(payload_start..payload_end).unwrap_or(&[]);
            if payload.len() < 16 {
                bail!("WAV fmt chunk shorter than 16 bytes");
            }
            let fmt_tag = read_u16_le(payload, 0)?;
            if fmt_tag != 1 {
                bail!("unsupported non-PCM WAV format tag {fmt_tag}");
            }
            let bps = read_u16_le(payload, 14)?;
            if !matches!(bps, 8 | 16 | 24) {
                bail!("unsupported PCM bit depth {bps}");
            }
            bits_per_sample = Some(bps);
        } else if chunk_id == b"data" {
            data_span = Some((payload_start, payload_end));
        }
        let pad = usize::from(!chunk_len.is_multiple_of(2));
        offset = payload_end
            .checked_add(pad)
            .context("WAV chunk offset overflow")?;
    }

    let bps = bits_per_sample.context("WAV missing fmt chunk")?;
    let (start, end) = data_span.context("WAV missing data chunk")?;
    let mut out = wav.to_vec();
    if (g - 1.0).abs() < f32::EPSILON {
        return Ok(out);
    }
    let Some(data) = out.get_mut(start..end) else {
        bail!("WAV data span out of bounds");
    };
    match bps {
        8 => {
            for sample in data.iter_mut() {
                let centered = f32::from(*sample) - 128.0;
                *sample = (centered * g + 128.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        16 => {
            for frame in data.chunks_exact_mut(2) {
                let raw = i16::from_le_bytes([frame[0], frame[1]]);
                let scaled = (f32::from(raw) * g)
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                    as i16;
                let bytes = scaled.to_le_bytes();
                frame[0] = bytes[0];
                frame[1] = bytes[1];
            }
        }
        24 => {
            const MIN_I24: f32 = -8_388_608.0;
            const MAX_I24: f32 = 8_388_607.0;
            for frame in data.chunks_exact_mut(3) {
                let sign = if (frame[2] & 0x80) != 0 { 0xFF } else { 0x00 };
                let raw = i32::from_le_bytes([frame[0], frame[1], frame[2], sign]);
                let scaled = ((raw as f32) * g).round().clamp(MIN_I24, MAX_I24) as i32;
                let bytes = scaled.to_le_bytes();
                frame[0] = bytes[0];
                frame[1] = bytes[1];
                frame[2] = bytes[2];
            }
        }
        _ => bail!("unsupported PCM bit depth {bps}"),
    }
    Ok(out)
}

/// Materialize (or return existing) gain-scaled WAV file in the target cache
/// directory (`<cache>/bigpicture-sounds/scaled/...` or
/// `<cache>/pack-trials/<id>/scaled-sounds/...`).
pub fn ensure_scaled_wav_cache(
    cache_root: &Path,
    target: &SoundCacheTarget,
    cue_key: &str,
    validated_wav: &[u8],
    volume: u32,
    gain: f32,
) -> Result<PathBuf> {
    validate_cache_segment(cue_key, "cue_key")?;
    let dir = target.dir_under(cache_root)?;
    let digest = Sha256::digest(validated_wav);
    let fingerprint = hex::encode(digest.get(..6).unwrap_or(&[]));
    let vol = volume.clamp(1, 100);
    let out_path = dir.join(format!("{cue_key}-{fingerprint}-v{vol}.wav"));
    if let Ok(meta) = std::fs::symlink_metadata(&out_path)
        && !meta.file_type().is_symlink()
        && meta.file_type().is_file()
    {
        return Ok(out_path);
    }
    let scaled = scale_pcm_wav_bytes(validated_wav, gain)?;
    irori_core_io::json_store::write_bytes(&out_path, &scaled)?;
    Ok(out_path)
}

/// Register a teardown hook invoked whenever [`invalidate_sound_pack_cache`]
/// runs (used by Big Picture audio controllers to drop active file handles
/// immediately before trial or pack removal).
pub fn register_sound_pack_invalidate_hook(hook: InvalidateHook) {
    INVALIDATE_HOOKS.lock().push(hook);
}

/// Clear the in-memory sound pack directory cache and invoke every registered
/// teardown hook so open audio handles are released immediately.
pub fn invalidate_sound_pack_cache() {
    *PACK_CACHE.lock() = None;
    let hooks: Vec<InvalidateHook> = INVALIDATE_HOOKS.lock().clone();
    for hook in hooks {
        hook();
    }
}

/// Alias matching the `sound_pack::invalidate_cache` service contract.
pub fn invalidate_cache() {
    invalidate_sound_pack_cache();
}

/// Invalidate in-memory caches, run teardown hooks, and delete the scaled WAV
/// cache directory for `target` under `cache_root`.
pub fn flush_scaled_sound_cache(cache_root: &Path, target: &SoundCacheTarget) -> Result<()> {
    invalidate_sound_pack_cache();
    let dir = target.dir_under(cache_root)?;
    remove_cache_dir_if_present(&dir)
}

/// Invalidate in-memory caches, run teardown hooks, and delete all installed
/// scaled WAV caches under `<cache_root>/bigpicture-sounds/scaled/`.
pub fn flush_all_installed_scaled_caches(cache_root: &Path) -> Result<()> {
    invalidate_sound_pack_cache();
    let dir = cache_root.join("bigpicture-sounds").join("scaled");
    remove_cache_dir_if_present(&dir)
}

fn remove_cache_dir_if_present(dir: &Path) -> Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing to remove symlinked sound cache {}", dir.display());
        }
        Ok(meta) if meta.file_type().is_dir() => {
            irori_core_io::fs_guard::remove_dir_all(dir)
                .with_context(|| format!("remove scaled sound cache {}", dir.display()))?;
            Ok(())
        }
        Ok(_) => bail!("sound cache path is not a directory: {}", dir.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("stat sound cache {}", dir.display())),
    }
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16> {
    let slice = buf
        .get(off..off.saturating_add(2))
        .context("unexpected EOF reading WAV u16")?;
    let arr: [u8; 2] = slice.try_into().context("WAV u16 length")?;
    Ok(u16::from_le_bytes(arr))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32> {
    let slice = buf
        .get(off..off.saturating_add(4))
        .context("unexpected EOF reading WAV u32")?;
    let arr: [u8; 4] = slice.try_into().context("WAV u32 length")?;
    Ok(u32::from_le_bytes(arr))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn sample_pcm16_wav(samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&44_100u32.to_le_bytes());
        out.extend_from_slice(&(44_100u32 * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn resolves_matching_wavs_case_insensitively() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("move.wav"), b"RIFF").unwrap();
        std::fs::write(dir.path().join("DECK_UI_TAB_TRANSITION_01.WAV"), b"RIFF").unwrap();

        assert_eq!(
            resolve_sound_pack_cue(dir.path(), &["move.wav", "deck_ui_navigation.wav"]),
            Some(dir.path().join("move.wav"))
        );
        assert_eq!(
            resolve_sound_pack_cue(dir.path(), &["tab.wav", "deck_ui_tab_transition_01.wav"]),
            Some(dir.path().join("DECK_UI_TAB_TRANSITION_01.WAV"))
        );
        assert_eq!(resolve_sound_pack_cue(dir.path(), &["bump.wav"]), None);
    }

    #[test]
    fn scales_pcm_wav_and_separates_installed_vs_trial_cache_roots() {
        let cache = tempfile::tempdir().unwrap();
        let wav = sample_pcm16_wav(&[0, 10_000, -10_000, 20_000]);

        let installed_target = SoundCacheTarget::InstalledPack("community.ember".into());
        let trial_target = SoundCacheTarget::TrialPack("trial-42".into());

        let p_inst =
            ensure_scaled_wav_cache(cache.path(), &installed_target, "move", &wav, 50, 0.5)
                .unwrap();
        let p_trial =
            ensure_scaled_wav_cache(cache.path(), &trial_target, "move", &wav, 50, 0.5).unwrap();

        assert!(
            p_inst.starts_with(
                cache
                    .path()
                    .join("bigpicture-sounds")
                    .join("scaled")
                    .join("community.ember")
            )
        );
        assert!(
            p_trial.starts_with(
                cache
                    .path()
                    .join("pack-trials")
                    .join("trial-42")
                    .join("scaled-sounds")
            )
        );
        assert!(p_inst.is_file() && p_trial.is_file());

        let scaled = std::fs::read(&p_inst).unwrap();
        let peak = scaled[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert_eq!(peak, 10_000);

        // Flushing trial cache removes only the trial scaled directory.
        flush_scaled_sound_cache(cache.path(), &trial_target).unwrap();
        assert!(!p_trial.exists());
        assert!(p_inst.is_file());

        // Path traversal IDs are rejected.
        assert!(
            SoundCacheTarget::InstalledPack("../escape".into())
                .dir_under(cache.path())
                .is_err()
        );
        assert!(
            SoundCacheTarget::TrialPack("a/b".into())
                .dir_under(cache.path())
                .is_err()
        );
    }

    #[test]
    fn invalidate_cache_clears_cached_scan_and_runs_hooks() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        register_sound_pack_invalidate_hook(Arc::new(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        }));

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("move.wav"), b"RIFF").unwrap();
        assert!(resolve_sound_pack_cue(dir.path(), &["move.wav"]).is_some());

        invalidate_cache();
        assert!(hits.load(Ordering::SeqCst) >= 1);
        assert!(PACK_CACHE.lock().is_none());
    }
}
