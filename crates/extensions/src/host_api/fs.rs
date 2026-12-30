//! Mediated read-only `host.fs.*` capability backed by
//! `irori_platform::confined_fs` (zero `unsafe` in `crates/extensions`).
//!
//! Security invariants:
//! - Permanently blocks sensitive OS/user roots (`$HOME/.ssh`, `$HOME/.gnupg`,
//!   `$HOME/.aws`, `$HOME/.kube`, `/etc`, `/proc`, `/sys`, `/dev`, `/root`,
//!   macOS system dirs, Windows system dirs) and Irori's own config, data,
//!   cache, and state directories (via `irori_core_io::fs_guard`).
//! - Uses `irori_platform::confined_fs::ConfinedDir` (`openat` + `O_NOFOLLOW`
//!   on Unix; reparse-point check + `GetFinalPathNameByHandleW` on Windows) so
//!   symlinks and `..` traversal are rejected without TOCTOU races.
//! - Caps file reads at 1 MiB ([`MAX_FS_READ_BYTES`]) and directory listings
//!   at 1,000 entries ([`MAX_FS_LIST_ENTRIES`]).

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use irori_core_io::fs_guard;
use irori_platform::confined_fs::ConfinedDir;
use serde::{Deserialize, Serialize};

/// Maximum bytes readable from a single file via `host.fs.read` (1 MiB).
pub const MAX_FS_READ_BYTES: u64 = 1024 * 1024;
/// Maximum directory entries returned by `host.fs.list`.
pub const MAX_FS_LIST_ENTRIES: usize = 1_000;

const UNIX_SENSITIVE_ROOTS: &[&str] = &[
    "/etc",
    "/proc",
    "/sys",
    "/dev",
    "/root",
    "/boot",
    "/run",
    "/var/run",
    "/sbin",
    "/usr/sbin",
];

const HOME_SENSITIVE_SUBDIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".pki",
    ".netrc",
    ".password-store",
    ".config/gcloud",
    ".config/gh",
    ".local/share/keyrings",
];

/// Configuration for the permanent sensitive-root blocklist checked by
/// `host.fs.*` (injectable for deterministic offline testing).
#[derive(Debug, Clone)]
pub struct ConfinedFsPolicy {
    pub home_dir: Option<PathBuf>,
    pub irori_roots: Vec<PathBuf>,
    pub extra_blocked_roots: Vec<PathBuf>,
}

impl ConfinedFsPolicy {
    /// Policy derived from the real home directory and `irori_core::Paths`.
    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        Self {
            home_dir: dirs::home_dir(),
            irori_roots: vec![
                paths.config.clone(),
                paths.data.clone(),
                paths.cache.clone(),
                paths.state_dir(),
            ],
            extra_blocked_roots: Vec::new(),
        }
    }

    /// Policy with explicit roots for isolated offline testing.
    pub fn with_roots(home_dir: Option<PathBuf>, irori_roots: Vec<PathBuf>) -> Self {
        Self {
            home_dir,
            irori_roots,
            extra_blocked_roots: Vec::new(),
        }
    }

    /// Return all permanently blocked sensitive roots (excluding `irori_roots`,
    /// which are checked separately via `fs_guard::check_outside_irori_dirs`).
    pub fn blocked_sensitive_roots(&self) -> Vec<PathBuf> {
        let mut blocked: Vec<PathBuf> = UNIX_SENSITIVE_ROOTS.iter().map(PathBuf::from).collect();
        if cfg!(target_os = "macos") {
            blocked.extend(
                ["/System", "/Library", "/private/etc", "/private/var/db"]
                    .iter()
                    .map(PathBuf::from),
            );
        }
        if cfg!(windows) {
            for var in ["SystemRoot", "WINDIR", "ProgramData"] {
                if let Some(val) = std::env::var_os(var) {
                    blocked.push(PathBuf::from(val));
                }
            }
        }
        if let Some(home) = &self.home_dir {
            for sub in HOME_SENSITIVE_SUBDIRS {
                blocked.push(home.join(sub));
            }
        }
        blocked.extend(self.extra_blocked_roots.iter().cloned());
        blocked
    }
}

/// Entry returned by `host.fs.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsDirEntry {
    pub name: String,
    pub is_file: bool,
    pub is_dir: bool,
}

/// Result returned by `host.fs.read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsReadResult {
    pub content: String,
    pub encoding: String,
    pub bytes: usize,
}

/// Metadata returned by `host.fs.stat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsStatResult {
    pub is_file: bool,
    pub is_dir: bool,
    pub size: u64,
}

/// Read-only confined filesystem capability for extension workers.
#[derive(Debug, Clone)]
pub struct ConfinedFsCapability {
    policy: ConfinedFsPolicy,
}

impl ConfinedFsCapability {
    pub fn new(policy: ConfinedFsPolicy) -> Self {
        Self { policy }
    }

    /// Validate that `root` is a safe, plain absolute path disjoint from all
    /// sensitive OS/user roots and all Irori config/data/cache/state dirs.
    pub fn validate_root(&self, root: &Path) -> Result<()> {
        if !root.is_absolute() || root.components().any(|c| c == Component::ParentDir) {
            bail!(
                "host.fs root must be a plain absolute path without '..': {}",
                root.display()
            );
        }
        let depth = root
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count();
        if depth == 0 {
            bail!("host.fs root must not be the filesystem root");
        }
        // Reject symlinks at the root itself before canonicalizing.
        if let Ok(meta) = std::fs::symlink_metadata(root)
            && meta.file_type().is_symlink()
        {
            bail!("host.fs root must not be a symlink: {}", root.display());
        }
        // Check bidirectional disjointness against Irori config/data/cache/state.
        fs_guard::check_outside_irori_dirs(root, &self.policy.irori_roots)
            .context("host.fs root overlaps protected Irori directory")?;

        // Check bidirectional disjointness against all permanent sensitive roots
        // (blocks both `$HOME/.ssh` directly AND granting `$HOME` which encloses it).
        let blocked = self.policy.blocked_sensitive_roots();
        fs_guard::check_outside_irori_dirs(root, &blocked)
            .context("host.fs root overlaps a permanently blocked sensitive root")?;

        // Also block `$HOME` itself even if none of the sensitive subdirs exist yet.
        if let Some(home) = &self.policy.home_dir {
            let norm_root = canonical_or_lexical(root);
            let norm_home = canonical_or_lexical(home);
            if norm_root == norm_home || norm_home.starts_with(&norm_root) {
                bail!("host.fs root must not be or enclose the user home directory");
            }
        }
        Ok(())
    }

    /// Verify `root` is explicitly listed in `granted_roots` and passes
    /// [`Self::validate_root`], then open it as a TOCTOU-free [`ConfinedDir`].
    fn open_granted_root(&self, granted_roots: &[String], root: &Path) -> Result<ConfinedDir> {
        self.validate_root(root)?;
        let req_norm = canonical_or_lexical(root);
        let is_granted = granted_roots.iter().any(|entry| {
            let p = Path::new(entry);
            p.is_absolute()
                && !p.components().any(|c| c == Component::ParentDir)
                && canonical_or_lexical(p) == req_norm
        });
        if !is_granted {
            bail!(
                "host.fs root {} is not in the extension's granted fs_read_roots",
                root.display()
            );
        }
        ConfinedDir::open_root(root).map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Read a regular file at `rel` inside granted `root` (<= 1 MiB, no
    /// symlinks, no `..`).
    pub fn read_file(
        &self,
        granted_roots: &[String],
        root: &Path,
        rel: &Path,
        encoding: Option<&str>,
    ) -> Result<FsReadResult> {
        let dir = self.open_granted_root(granted_roots, root)?;
        let bytes = dir
            .read_file_bounded(rel, MAX_FS_READ_BYTES)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let byte_len = bytes.len();
        match encoding.unwrap_or("utf8") {
            "utf8" => {
                let text = String::from_utf8(bytes).context(
                    "host.fs.read file is not valid UTF-8 (use encoding='base64' for binary files)",
                )?;
                Ok(FsReadResult {
                    content: text,
                    encoding: "utf8".into(),
                    bytes: byte_len,
                })
            }
            "base64" => Ok(FsReadResult {
                content: base64::engine::general_purpose::STANDARD.encode(&bytes),
                encoding: "base64".into(),
                bytes: byte_len,
            }),
            other => bail!("unsupported host.fs.read encoding `{other}`"),
        }
    }

    /// List entries of directory `rel` inside granted `root` (<= 1,000 entries,
    /// rejecting symlinks and `..`).
    pub fn list_dir(
        &self,
        granted_roots: &[String],
        root: &Path,
        rel: &Path,
    ) -> Result<Vec<FsDirEntry>> {
        let base = self.open_granted_root(granted_roots, root)?;
        let target = base.open_dir(rel).map_err(|e| anyhow::anyhow!("{e}"))?;
        let read_dir = std::fs::read_dir(target.canonical_path())
            .context("read confined directory entries")?;
        let mut entries = Vec::new();
        for item in read_dir {
            let entry = item.context("iterate confined directory entry")?;
            let ftype = entry.file_type().context("inspect confined entry type")?;
            if ftype.is_symlink() {
                continue;
            }
            if entries.len() >= MAX_FS_LIST_ENTRIES {
                bail!("directory exceeds limit of {MAX_FS_LIST_ENTRIES} entries");
            }
            entries.push(FsDirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                is_file: ftype.is_file(),
                is_dir: ftype.is_dir(),
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Inspect basic metadata of a file or directory at `rel` inside granted
    /// `root` without following symlinks.
    pub fn stat(&self, granted_roots: &[String], root: &Path, rel: &Path) -> Result<FsStatResult> {
        let base = self.open_granted_root(granted_roots, root)?;
        if let Ok(file) = base.open_file(rel) {
            let meta = file.metadata().context("stat confined file")?;
            return Ok(FsStatResult {
                is_file: meta.is_file(),
                is_dir: false,
                size: meta.len(),
            });
        }
        let sub = base.open_dir(rel).map_err(|e| anyhow::anyhow!("{e}"))?;
        let meta = std::fs::symlink_metadata(sub.canonical_path()).context("stat confined dir")?;
        if meta.file_type().is_symlink() {
            bail!("symlink rejected during host.fs.stat");
        }
        Ok(FsStatResult {
            is_file: false,
            is_dir: meta.is_dir(),
            size: 0,
        })
    }
}

fn canonical_or_lexical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        path.components()
            .filter(|c| !matches!(c, Component::CurDir))
            .collect()
    })
}
