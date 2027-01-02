//! Mediated read-only `host.fs.*` capability backed by `irori_platform::confined_fs`.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use irori_core_io::fs_guard;
use irori_platform::confined_fs::ConfinedDir;
use serde::{Deserialize, Serialize};

pub const MAX_FS_READ_BYTES: u64 = 1024 * 1024;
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

#[derive(Debug, Clone)]
pub struct ConfinedFsPolicy {
    pub home_dir: Option<PathBuf>,
    pub irori_roots: Vec<PathBuf>,
    pub extra_blocked_roots: Vec<PathBuf>,
}

impl ConfinedFsPolicy {
    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        Self::with_roots(
            dirs::home_dir(),
            vec![
                paths.config.clone(),
                paths.data.clone(),
                paths.cache.clone(),
                paths.state_dir(),
            ],
        )
    }

    pub fn with_roots(home_dir: Option<PathBuf>, irori_roots: Vec<PathBuf>) -> Self {
        Self {
            home_dir,
            irori_roots,
            extra_blocked_roots: Vec::new(),
        }
    }

    pub fn blocked_sensitive_roots(&self) -> Vec<PathBuf> {
        let mut blocked: Vec<PathBuf> = UNIX_SENSITIVE_ROOTS.iter().map(PathBuf::from).collect();
        if cfg!(target_os = "macos") {
            blocked.extend(
                ["/System", "/Library", "/private/etc", "/private/var/db"].map(PathBuf::from),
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
            blocked.extend(HOME_SENSITIVE_SUBDIRS.iter().map(|sub| home.join(sub)));
        }
        blocked.extend(self.extra_blocked_roots.iter().cloned());
        blocked
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsDirEntry {
    pub name: String,
    pub is_file: bool,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsReadResult {
    pub content: String,
    pub encoding: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsStatResult {
    pub is_file: bool,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct ConfinedFsCapability {
    policy: ConfinedFsPolicy,
}

impl ConfinedFsCapability {
    pub fn new(policy: ConfinedFsPolicy) -> Self {
        Self { policy }
    }

    pub fn validate_root(&self, root: &Path) -> Result<()> {
        if !root.is_absolute() || root.components().any(|c| c == Component::ParentDir) {
            bail!(
                "host.fs root must be a plain absolute path without '..': {}",
                root.display()
            );
        }
        if root
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count()
            == 0
        {
            bail!("host.fs root must not be the filesystem root");
        }
        if std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink()) {
            bail!("host.fs root must not be a symlink: {}", root.display());
        }
        fs_guard::check_outside_irori_dirs(root, &self.policy.irori_roots)
            .context("host.fs root overlaps protected Irori directory")?;
        fs_guard::check_outside_irori_dirs(root, &self.policy.blocked_sensitive_roots())
            .context("host.fs root overlaps a permanently blocked sensitive root")?;
        if let Some(home) = &self.policy.home_dir {
            let (nr, nh) = (canonical_or_lexical(root), canonical_or_lexical(home));
            if nr == nh || nh.starts_with(&nr) {
                bail!("host.fs root must not be or enclose the user home directory");
            }
        }
        Ok(())
    }

    fn open_granted_root(&self, granted_roots: &[String], root: &Path) -> Result<ConfinedDir> {
        self.validate_root(root)?;
        let req_norm = canonical_or_lexical(root);
        let granted = granted_roots.iter().any(|entry| {
            let p = Path::new(entry);
            p.is_absolute()
                && !p.components().any(|c| c == Component::ParentDir)
                && canonical_or_lexical(p) == req_norm
        });
        if !granted {
            bail!(
                "host.fs root {} is not in the extension's granted fs_read_roots",
                root.display()
            );
        }
        ConfinedDir::open_root(root).map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub fn read_file(
        &self,
        granted_roots: &[String],
        root: &Path,
        rel: &Path,
        encoding: Option<&str>,
    ) -> Result<FsReadResult> {
        let bytes = self
            .open_granted_root(granted_roots, root)?
            .read_file_bounded(rel, MAX_FS_READ_BYTES)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let byte_len = bytes.len();
        match encoding.unwrap_or("utf8") {
            "utf8" => Ok(FsReadResult {
                content: String::from_utf8(bytes).context(
                    "host.fs.read file is not valid UTF-8 (use encoding='base64' for binary files)",
                )?,
                encoding: "utf8".into(),
                bytes: byte_len,
            }),
            "base64" => Ok(FsReadResult {
                content: base64::engine::general_purpose::STANDARD.encode(&bytes),
                encoding: "base64".into(),
                bytes: byte_len,
            }),
            other => bail!("unsupported host.fs.read encoding `{other}`"),
        }
    }

    pub fn list_dir(
        &self,
        granted_roots: &[String],
        root: &Path,
        rel: &Path,
    ) -> Result<Vec<FsDirEntry>> {
        let target = self
            .open_granted_root(granted_roots, root)?
            .open_dir(rel)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut entries = Vec::new();
        for item in
            std::fs::read_dir(target.canonical_path()).context("read confined directory entries")?
        {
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
