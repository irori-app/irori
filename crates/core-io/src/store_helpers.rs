//! Shared persistence, path resolution, and guarded filesystem helpers used
//! across `crates/store-*` adapters.
//!
//! Credential files (`auth.json`) stay in each store crate because `irori-core`
//! has zero workspace dependencies and does not depend on `irori-secrets`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;

use irori_core::install::InstallRequest;
use irori_core::paths::{self, ProtectedDirs};
use irori_core::{runner::Runner, task};

use crate::exe_detect::{DetectResult, ExecutableSource};
use crate::{fs_guard, json_store};

/// Standard two-directory layout (`config` + `cache`) shared by stores that
/// persist `auth.json`, `installed.json`, `pending.json`, and `library.json`.
#[derive(Debug, Clone)]
pub struct StoreLayout {
    pub config: PathBuf,
    pub cache: PathBuf,
}

impl StoreLayout {
    /// Default on-disk directories for `runner` under process-wide [`paths::Paths`].
    pub fn for_runner(runner: &Runner) -> Self {
        let p = paths::Paths::get();
        Self {
            config: p.store_config_dir(runner),
            cache: p.store_cache_dir(runner),
        }
    }

    pub fn new(config: PathBuf, cache: PathBuf) -> Self {
        Self { config, cache }
    }

    pub fn auth_file(&self) -> PathBuf {
        self.config.join("auth.json")
    }

    pub fn installed_file(&self) -> PathBuf {
        self.config.join("installed.json")
    }

    pub fn pending_file(&self) -> PathBuf {
        self.config.join("pending.json")
    }

    pub fn library_file(&self) -> PathBuf {
        self.cache.join("library.json")
    }
}

/// Run a blocking closure on the shared type-erased Tokio blocking pool
/// ([`task::spawn_blocking`]), avoiding per-closure Tokio task harness
/// monomorphization across store crates.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    task::spawn_blocking(f)
        .await
        .context("a background task failed")
}

/// Run a fallible blocking closure on the shared blocking pool and flatten
/// the join and inner errors.
pub async fn blocking_try<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    blocking(f).await?
}

/// Read an atomic JSON record file, falling back to `T::default()` if missing
/// or corrupt (logged by [`json_store::read_or_default`]).
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    json_store::read_or_default(path)
}

/// Write an atomic pretty JSON record file with a human-readable context label
/// (for example `"installed itch.io games"`).
pub fn save_json<T: Serialize + ?Sized>(path: &Path, value: &T, label: &str) -> Result<()> {
    json_store::write(path, value).with_context(|| format!("Could not save {label}"))
}

/// Build `<dir>/<sanitized(key)>.<ext>` safely for per-game state, manifest,
/// or cache files.
pub fn sanitized_file(dir: &Path, key: &str, ext: &str) -> PathBuf {
    dir.join(format!("{}.{ext}", paths::sanitize(key)))
}

/// Resolve the base install directory from `request.path` (expanding `~`) or
/// fall back to `settings.install_folder(runner)`.
pub fn resolve_install_base(
    request: &InstallRequest,
    runner: &Runner,
    settings: &impl ProtectedDirs,
) -> PathBuf {
    if request.path.as_os_str().is_empty() {
        paths::expand_home(&settings.install_folder_for(runner))
    } else {
        paths::expand_home(&request.path.to_string_lossy())
    }
}

/// Resolve `<base>/<sanitized_folder>`, using `fallback_id` when `folder_name`
/// is empty or whitespace.
pub fn resolve_install_dir(
    request: &InstallRequest,
    runner: &Runner,
    folder_name: &str,
    fallback_id: &str,
    settings: &impl ProtectedDirs,
) -> PathBuf {
    let raw = folder_name.trim();
    let chosen = if raw.is_empty() { fallback_id } else { raw };
    resolve_install_base(request, runner, settings).join(paths::sanitize(chosen))
}

/// Fail unless `path` is an existing directory (used by `Store::import`).
pub fn validate_existing_dir(path: &Path) -> Result<()> {
    if !path.is_dir() {
        bail!("{} is not a folder", path.display());
    }
    Ok(())
}

/// Resolve a stored executable or config path relative to `install_root`,
/// preserving absolute paths and returning `None` for empty/whitespace values.
pub fn resolve_in_install(install_root: &str, rel_or_abs: &str) -> Option<PathBuf> {
    let trimmed = rel_or_abs.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        Some(p.to_path_buf())
    } else {
        Some(Path::new(install_root).join(p))
    }
}

/// `<parent>/.<name>.<suffix>` next to `dir` (for staging or update backups).
pub fn sibling_dir(dir: &Path, suffix: &str) -> PathBuf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dir.with_file_name(format!(".{name}.{suffix}"))
}

/// Delete `dir` recursively after verifying [`fs_guard::ensure_deletable`].
/// Returns `Ok(())` when `dir` does not exist. Blocking.
pub fn remove_dir_protected(dir: &Path, app: &impl ProtectedDirs) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    fs_guard::remove_guarded_dir_all(dir, app)
        .with_context(|| format!("Could not delete {}", dir.display()))
}

/// Async wrapper around [`remove_dir_protected`] on the shared blocking pool.
pub async fn remove_dir_protected_async<S: ProtectedDirs + Send + Sync + 'static>(
    dir: PathBuf,
    app: S,
) -> Result<()> {
    blocking_try(move || remove_dir_protected(&dir, &app)).await
}

/// Best-effort guarded removal of a temporary or staging folder: verifies
/// [`fs_guard::ensure_deletable`], removes if safe, and logs warnings instead
/// of failing. Blocking.
pub fn discard_dir_protected(dir: &Path, app: &impl ProtectedDirs) {
    if !dir.exists() {
        return;
    }
    if let Err(e) = fs_guard::ensure_deletable(dir, app) {
        tracing::warn!("refusing to discard {}: {e:#}", dir.display());
        return;
    }
    if let Err(e) = fs_guard::remove_dir_all(dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("discarding {}: {e}", dir.display());
    }
}

/// Async wrapper around [`discard_dir_protected`] on the shared blocking pool.
pub async fn discard_dir_protected_async<S: ProtectedDirs + Send + Sync + 'static>(
    dir: PathBuf,
    app: S,
) {
    let _ = blocking(move || discard_dir_protected(&dir, &app)).await;
}

/// Delete a single file, ignoring `NotFound` and logging other I/O errors.
pub fn remove_file_quietly(path: &Path) {
    if let Err(e) = std::fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing {}: {e}", path.display());
    }
}

/// Atomically replace `install_dir` with `new_dir` via a sibling backup
/// `<parent>/.<name>.<backup_suffix>`, restoring the backup on rename failure
/// and removing the backup through [`fs_guard::ensure_deletable`]. Blocking.
pub fn swap_install_dir(
    new_dir: &Path,
    install_dir: &Path,
    backup_suffix: &str,
    app: &impl ProtectedDirs,
) -> Result<()> {
    let old = sibling_dir(install_dir, backup_suffix);
    remove_dir_protected(&old, app)?;
    if install_dir.exists() {
        std::fs::rename(install_dir, &old)
            .with_context(|| format!("moving {} aside", install_dir.display()))?;
    }
    if let Err(e) = std::fs::rename(new_dir, install_dir) {
        let _ = std::fs::rename(&old, install_dir);
        return Err(e).with_context(|| format!("replacing {}", install_dir.display()));
    }
    discard_dir_protected(&old, app);
    Ok(())
}

/// Total size in bytes of regular files under `root` (iterative walk, skipping
/// symlinks to prevent double-counting or cycles). Blocking.
pub fn dir_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Selected executable metadata returned by [`pick_updated_executable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenExecutable {
    pub path: String,
    pub source: ExecutableSource,
    pub ambiguous: bool,
    pub user_chosen: bool,
}

/// Preserve a user-chosen executable across updates if it still exists on disk;
/// otherwise adopt the best automatic detection result, optionally keeping the
/// previous recorded executable as fallback when detection finds nothing.
pub fn pick_updated_executable(
    install_dir: &Path,
    previous: Option<(&str, ExecutableSource, bool, bool)>,
    detected: &DetectResult,
    keep_previous_fallback: bool,
) -> ChosenExecutable {
    if let Some((prev_exe, _, _, true)) = previous
        && let Some(resolved) = resolve_in_install(&install_dir.to_string_lossy(), prev_exe)
        && resolved.exists()
    {
        return ChosenExecutable {
            path: prev_exe.to_string(),
            source: ExecutableSource::UserChosen,
            ambiguous: false,
            user_chosen: true,
        };
    }
    if let Some(best) = &detected.best {
        return ChosenExecutable {
            path: best.rel_string(),
            source: best.source,
            ambiguous: detected.is_ambiguous(),
            user_chosen: false,
        };
    }
    if keep_previous_fallback
        && let Some((prev_exe, source, ambiguous, user_chosen)) = previous
        && !prev_exe.is_empty()
    {
        return ChosenExecutable {
            path: prev_exe.to_string(),
            source,
            ambiguous,
            user_chosen,
        };
    }
    ChosenExecutable {
        path: String::new(),
        source: ExecutableSource::Unknown,
        ambiguous: false,
        user_chosen: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_in_install_handles_relative_absolute_and_empty() {
        assert_eq!(resolve_in_install("/games/a", ""), None);
        assert_eq!(resolve_in_install("/games/a", "   "), None);
        assert_eq!(
            resolve_in_install("/games/a", "bin/game.exe"),
            Some(PathBuf::from("/games/a/bin/game.exe"))
        );
        let abs = if cfg!(windows) {
            r"C:\abs\game.exe"
        } else {
            "/abs/game.exe"
        };
        assert_eq!(
            resolve_in_install("/games/a", abs),
            Some(PathBuf::from(abs))
        );
    }

    #[test]
    fn sibling_dir_and_sanitized_file_format_names() {
        let dir = Path::new("/games/Irori/Hades");
        assert_eq!(
            sibling_dir(dir, "itch-old"),
            PathBuf::from("/games/Irori/.Hades.itch-old")
        );
        let f = sanitized_file(Path::new("/cfg/manifests"), "a/b:c", "json");
        assert_eq!(f.parent(), Some(Path::new("/cfg/manifests")));
        assert!(f.file_name().unwrap().to_string_lossy().ends_with(".json"));
        assert!(!f.file_name().unwrap().to_string_lossy().contains('/'));
    }

    #[test]
    fn dir_size_counts_regular_files_only() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        std::fs::write(tmp.path().join("a/b/one"), [1u8; 12]).unwrap();
        std::fs::write(tmp.path().join("two"), [2u8; 5]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("two"), tmp.path().join("link")).unwrap();
        assert_eq!(dir_size(tmp.path()), 17);
    }

    #[test]
    fn swap_install_dir_replaces_and_removes_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("root/games");
        let cur = nested.join("Game");
        let fresh = nested.join(".Game.new");
        std::fs::create_dir_all(&cur).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(cur.join("v.txt"), b"old").unwrap();
        std::fs::write(fresh.join("v.txt"), b"new").unwrap();

        struct DummyDirs;
        impl ProtectedDirs for DummyDirs {
            fn protected_root_paths(&self) -> [&str; 4] {
                ["", "", "", ""]
            }
            fn install_folder_for(&self, _runner: &Runner) -> String {
                String::new()
            }
        }
        let app = DummyDirs;
        swap_install_dir(&fresh, &cur, "test-old", &app).unwrap();
        assert_eq!(std::fs::read(cur.join("v.txt")).unwrap(), b"new");
        assert!(!fresh.exists());
        assert!(!sibling_dir(&cur, "test-old").exists());
    }

    #[test]
    fn validate_existing_dir_rejects_files_and_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(validate_existing_dir(tmp.path()).is_ok());
        assert!(validate_existing_dir(&file).is_err());
        assert!(validate_existing_dir(&tmp.path().join("missing")).is_err());
    }

    #[test]
    fn remove_file_quietly_ignores_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("gone.json");
        remove_file_quietly(&f);
        std::fs::write(&f, b"{}").unwrap();
        remove_file_quietly(&f);
        assert!(!f.exists());
    }
}
