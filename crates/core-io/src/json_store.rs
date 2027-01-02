//! Small JSON files written atomically (write to a temp file, then rename), so
//! a crash never leaves a half-written settings or state file.

use std::io::{BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Decode JSON from a `&str` via [`serde_json::from_slice`] so `StrRead` and
/// `SliceRead` callers share one `serde_json::Deserializer` monomorphization.
pub fn from_str<'a, T: Deserialize<'a>>(s: &'a str) -> serde_json::Result<T> {
    serde_json::from_slice(s.as_bytes())
}

/// Read and decode; `Ok(None)` when the file does not exist. On a Mac whose
/// account was renamed, paths under the old home read as the current one
/// ([`crate::home_rename`]).
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let bytes = if crate::home_rename::is_enabled() {
                crate::home_rename::remap_loaded(&bytes, path).unwrap_or(bytes)
            } else {
                bytes
            };
            let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            Ok(Some(serde_json::from_slice(body).with_context(|| {
                format!("invalid JSON in {}", path.display())
            })?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Read and decode a required regular JSON file up to `max_bytes` bytes.
/// Follows valid symlinks to regular files while rejecting directories, FIFOs,
/// sockets, device nodes, missing files, and oversized payloads.
pub fn read_bounded<T: DeserializeOwned>(path: &Path, max_bytes: u64) -> Result<T> {
    let file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("inspecting {}", path.display()))?;
    anyhow::ensure!(meta.is_file(), "{} is not a regular file", path.display());
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading {}", path.display()))?;
    anyhow::ensure!(
        bytes.len() as u64 <= max_bytes,
        "{} exceeds maximum allowed size ({max_bytes} bytes)",
        path.display()
    );
    let bytes = if crate::home_rename::is_enabled() {
        crate::home_rename::remap_loaded(&bytes, path).unwrap_or(bytes)
    } else {
        bytes
    };
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(body).with_context(|| format!("invalid JSON in {}", path.display()))
}

/// Read, falling back to `Default` on a missing or corrupt file (logged).
pub fn read_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match read(path) {
        Ok(Some(v)) => v,
        Ok(None) => T::default(),
        Err(e) => {
            tracing::warn!("{e:#}; using defaults");
            T::default()
        }
    }
}

/// Encode as pretty JSON and atomically replace `path` via streaming [`BufWriter`].
pub fn write<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, |file| {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, value)?;
        writer.flush()?;
        Ok(())
    })
}

/// Encode as compact JSON and atomically replace `path` via streaming [`BufWriter`].
pub fn write_compact<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, |file| {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
        Ok(())
    })
}

pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic(path, |file| {
        file.write_all(bytes)?;
        Ok(())
    })
}

/// Atomically write `out` via a unique sibling `<name>.<pid>.<seq>.tmp` file,
/// creating parent directories and cleaning up the temporary file on any error.
pub fn write_atomic_path(out: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = out
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(format!(".{}.{seq}.tmp", std::process::id()));
    let tmp = out.with_file_name(name);
    let res = write(&tmp).and_then(|()| std::fs::rename(&tmp, out).map_err(anyhow::Error::from));
    if res.is_err()
        && let Err(err) = std::fs::remove_file(&tmp)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!("removing temporary file {}: {err}", tmp.display());
    }
    res
}

/// Scan `<config>/games/<runner>/<stem>.json` once so batch callers avoid
/// probing nonexistent per-game override files one by one.
pub fn existing_game_settings_files()
-> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut out: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    let root = irori_core::Paths::get().config.join("games");
    let Ok(runners) = std::fs::read_dir(&root) else {
        return out;
    };
    for runner_entry in runners.flatten() {
        let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
            continue;
        };
        let runner_name = runner_entry.file_name().to_string_lossy().into_owned();
        let mut stems = std::collections::HashSet::new();
        for file_entry in files.flatten() {
            let path = file_entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                stems.insert(stem.to_owned());
            }
        }
        if !stems.is_empty() {
            out.insert(runner_name, stems);
        }
    }
    out
}

fn write_atomic(
    path: &Path,
    write_fn: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("json"),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // A new file, so a link placed at this name is never followed.
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .with_context(|| format!("creating {}", tmp.display()))
        .and_then(|mut f| write_fn(&mut f).with_context(|| format!("writing {}", tmp.display())))
        .and_then(|()| {
            std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Minimum age before an orphaned `<name>.<ext>.<pid>.<seq>.tmp` file from
/// another process is considered stale and safe to remove on startup.
const STALE_TEMP_MIN_AGE: Duration = Duration::from_secs(300);

/// Extract the writer PID from an atomic temp filename (`<prefix>.<pid>.<seq>.tmp`).
fn parse_atomic_temp_pid(name: &str) -> Option<u32> {
    let rest = name.strip_suffix(".tmp")?;
    let (rest, seq) = rest.rsplit_once('.')?;
    seq.parse::<u64>().ok()?;
    let (prefix, pid_str) = rest.rsplit_once('.')?;
    if prefix.is_empty() {
        return None;
    }
    pid_str.parse::<u32>().ok()
}

/// Remove orphaned `json_store` temp files in `dirs` whose PID differs from
/// the current process and whose modification time is at least `min_age` old.
/// Never follows symlinks or removes directories. Returns the number removed.
pub fn sweep_stale_temps(dirs: &[&Path], min_age: Duration) -> usize {
    let my_pid = std::process::id();
    let now = SystemTime::now();
    let mut removed = 0;

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_file() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            let Some(pid) = parse_atomic_temp_pid(name) else {
                continue;
            };
            if pid == my_pid {
                continue;
            }
            if !min_age.is_zero() {
                let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                    continue;
                };
                let Ok(age) = now.duration_since(modified) else {
                    continue;
                };
                if age < min_age {
                    continue;
                }
            }
            match std::fs::remove_file(entry.path()) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => tracing::debug!("keeping stale temp {}: {e}", entry.path().display()),
            }
        }
    }
    removed
}

/// Sweep orphaned `json_store` temp files across Irori's config (depth 1),
/// state, and cache directories. Never descends into `data/` (games/prefixes).
pub fn sweep_stale_temps_for_paths(paths: &irori_core::Paths) -> usize {
    let mut dirs: Vec<PathBuf> = vec![paths.config.clone(), paths.state_dir(), paths.cache.clone()];
    if let Ok(entries) = std::fs::read_dir(&paths.config) {
        for entry in entries.flatten() {
            if entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
                let sub = entry.path();
                if !dirs.contains(&sub) {
                    dirs.push(sub);
                }
            }
        }
    }
    let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    sweep_stale_temps(&refs, STALE_TEMP_MIN_AGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b.json");
        assert!(read::<Vec<u32>>(&p).unwrap().is_none());
        write(&p, &vec![1u32, 2]).unwrap();
        assert_eq!(read::<Vec<u32>>(&p).unwrap(), Some(vec![1, 2]));
        std::fs::write(&p, b"{").unwrap();
        assert_eq!(read_or_default::<Vec<u32>>(&p), Vec::<u32>::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_temp_name_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::write(&outside, "kept").unwrap();
        let p = dir.path().join("a.txt");
        std::os::unix::fs::symlink(&outside, dir.path().join("a.txt.tmp")).unwrap();
        write_bytes(&p, b"new").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        assert_eq!(std::fs::read(&outside).unwrap(), b"kept");
    }

    #[test]
    fn sweep_stale_temps_removes_only_other_pid_atomic_files() {
        let dir = tempfile::tempdir().unwrap();
        let other_pid = std::process::id().wrapping_add(1).max(1);
        let stale = dir.path().join(format!("settings.json.{other_pid}.0.tmp"));
        let own = dir
            .path()
            .join(format!("settings.json.{}.1.tmp", std::process::id()));
        let normal = dir.path().join("settings.json");
        let unrelated_tmp = dir.path().join("notes.tmp");
        std::fs::write(&stale, b"partial").unwrap();
        std::fs::write(&own, b"in-flight").unwrap();
        std::fs::write(&normal, b"{}").unwrap();
        std::fs::write(&unrelated_tmp, b"keep").unwrap();

        #[cfg(unix)]
        let link = {
            let link = dir.path().join(format!("link.json.{other_pid}.2.tmp"));
            std::os::unix::fs::symlink(&normal, &link).unwrap();
            link
        };

        // Respect min_age: brand-new files are untouched when min_age is large.
        assert_eq!(
            sweep_stale_temps(&[dir.path()], Duration::from_secs(3600)),
            0
        );
        assert!(stale.exists());

        // With zero min_age, only the other-PID atomic temp regular file is removed.
        assert_eq!(sweep_stale_temps(&[dir.path()], Duration::ZERO), 1);
        assert!(!stale.exists());
        assert!(own.exists());
        assert!(normal.exists());
        assert!(unrelated_tmp.exists());
        #[cfg(unix)]
        assert!(link.symlink_metadata().is_ok());
    }

    #[test]
    fn read_strips_leading_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bom.json");
        std::fs::write(&p, "\u{FEFF}{\"ok\":true}").unwrap();
        let parsed: Option<serde_json::Value> = read(&p).unwrap();
        assert_eq!(parsed, Some(serde_json::json!({"ok": true})));
    }

    #[test]
    fn write_atomic_path_creates_overwrites_and_cleans_up_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nested/file.dat");

        write_atomic_path(&target, |tmp| {
            std::fs::write(tmp, b"v1")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v1");

        write_atomic_path(&target, |tmp| {
            std::fs::write(tmp, b"v2")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v2");

        let err = write_atomic_path(&target, |tmp| {
            std::fs::write(tmp, b"partial")?;
            anyhow::bail!("simulated failure")
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"v2");

        let leftover_tmps: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty(), "leftover tmp: {leftover_tmps:?}");
    }
}
