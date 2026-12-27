//! Reading and writing one secret file: an encrypted envelope, or plain JSON
//! when there is no keyring.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};

use aes_gcm::aead::{Aead as _, Generate as _};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::vault::Vault;
use crate::{UnreadableReason, UnreadableReport};

struct FailureState {
    files: BTreeMap<PathBuf, UnreadableReason>,
    saw_locked: bool,
}

impl FailureState {
    const fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            saw_locked: false,
        }
    }
}

/// Tracks sealed secret files that failed to open in this run, along with the
/// reason each failed.
pub(crate) struct FailureTracker {
    inner: Mutex<FailureState>,
}

impl FailureTracker {
    pub(crate) const fn new() -> Self {
        Self {
            inner: Mutex::new(FailureState::new()),
        }
    }

    pub(crate) fn record(&self, path: &Path, reason: UnreadableReason) {
        if let Ok(mut state) = self.inner.lock() {
            state.files.insert(path.to_path_buf(), reason);
            if reason == UnreadableReason::LockedOrUnavailable {
                state.saw_locked = true;
            }
        }
    }

    pub(crate) fn clear_path(&self, path: &Path) {
        if let Ok(mut state) = self.inner.lock() {
            state.files.remove(path);
        }
    }

    pub(crate) fn clear_all(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.files.clear();
            state.saw_locked = false;
        }
    }

    pub(crate) fn has_any(&self) -> bool {
        self.inner.lock().is_ok_and(|s| !s.files.is_empty())
    }

    pub(crate) fn blocks_key_creation(&self) -> bool {
        self.inner.lock().is_ok_and(|s| {
            s.saw_locked
                || s.files
                    .values()
                    .any(|r| *r == UnreadableReason::LockedOrUnavailable)
        })
    }

    pub(crate) fn primary_reason(&self) -> Option<UnreadableReason> {
        let state = self.inner.lock().ok()?;
        if state
            .files
            .values()
            .any(|r| *r == UnreadableReason::LockedOrUnavailable)
        {
            Some(UnreadableReason::LockedOrUnavailable)
        } else if state
            .files
            .values()
            .any(|r| *r == UnreadableReason::KeyMismatch)
        {
            Some(UnreadableReason::KeyMismatch)
        } else {
            None
        }
    }

    pub(crate) fn report(&self) -> UnreadableReport {
        let files = self
            .inner
            .lock()
            .map(|s| s.files.iter().map(|(p, r)| (p.clone(), *r)).collect())
            .unwrap_or_default();
        UnreadableReport { files }
    }
}

const VERSION: u32 = 1;

/// What an encrypted file holds on disk. The name of the first field is what
/// tells it from a plain login.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sealed {
    irori_sealed: u32,
    nonce: String,
    data: String,
}

impl Sealed {
    fn seal(cipher: &Aes256Gcm, plain: &[u8]) -> Result<Self> {
        let nonce = Nonce::generate();
        let data = cipher
            .encrypt(&nonce, plain)
            .map_err(|_| anyhow!("Could not encrypt the saved login"))?;
        Ok(Self {
            irori_sealed: VERSION,
            nonce: STANDARD.encode(nonce),
            data: STANDARD.encode(data),
        })
    }

    fn open(&self, cipher: &Aes256Gcm) -> Result<Vec<u8>> {
        if self.irori_sealed != VERSION {
            bail!("The saved login was written by a newer version of Irori");
        }
        let nonce = STANDARD.decode(&self.nonce).ok();
        let data = STANDARD.decode(&self.data).ok();
        let (Some(nonce), Some(data)) = (nonce, data) else {
            bail!("The saved login is damaged");
        };
        let nonce: [u8; 12] = nonce
            .try_into()
            .map_err(|_| anyhow!("The saved login is damaged"))?;
        let nonce = Nonce::from(nonce);
        cipher
            .decrypt(&nonce, data.as_slice())
            .map_err(|_| anyhow!("The saved login does not match the key in the system keyring"))
    }
}

/// How `read` and `write` interact with the OS keyring.
#[derive(Clone, Copy)]
pub(crate) enum Storage<'a> {
    /// Plaintext JSON mode (used by tests before the OS keyring is enabled).
    Plain,
    /// OS keyring encryption vault enabled.
    Vault(&'a Vault),
    /// Keyring intentionally skipped (read-only CLI commands): sealed files
    /// read as `Ok(None)` without touching the keyring, plain files remain
    /// readable without modifying them, and writes fail closed.
    Skipped,
}

impl<'a> From<Option<&'a Vault>> for Storage<'a> {
    fn from(vault: Option<&'a Vault>) -> Self {
        match vault {
            Some(v) => Self::Vault(v),
            None => Self::Plain,
        }
    }
}

pub(crate) fn read<'a, T: DeserializeOwned>(
    storage: impl Into<Storage<'a>>,
    path: &Path,
    failures: &FailureTracker,
) -> Result<Option<T>> {
    let storage = storage.into();
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    if let Ok(sealed) = serde_json::from_slice::<Sealed>(&bytes) {
        let vault = match storage {
            Storage::Skipped => {
                tracing::debug!(
                    "skipping sealed {}: system keyring disabled for this command",
                    path.display()
                );
                return Ok(None);
            }
            Storage::Vault(vault) => Some(vault),
            Storage::Plain => None,
        };
        let Some(cipher) = vault.and_then(Vault::cipher_for_read) else {
            failures.record(path, UnreadableReason::LockedOrUnavailable);
            return Err(anyhow!("The system keyring is locked or unavailable"))
                .with_context(|| format!("opening {}", path.display()));
        };
        let plain = sealed
            .open(&cipher)
            .inspect_err(|_| failures.record(path, UnreadableReason::KeyMismatch))
            .with_context(|| format!("opening {}", path.display()))?;
        failures.clear_path(path);
        return serde_json::from_slice(&plain)
            .map(Some)
            .with_context(|| format!("invalid JSON in {}", path.display()));
    }
    let value = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid JSON in {}", path.display()))?;
    failures.clear_path(path);
    if matches!(storage, Storage::Skipped) {
        return Ok(Some(value));
    }
    let vault = match storage {
        Storage::Vault(vault) => Some(vault),
        Storage::Plain | Storage::Skipped => None,
    };
    // Avoid creating a new keyring key while upgrading a plain file if another
    // sealed file already failed to open in this run.
    let cipher = (!failures.has_any() && !failures.blocks_key_creation())
        .then(|| vault.and_then(|v| v.cipher_for_write(true)))
        .flatten();
    match cipher {
        Some(cipher) => {
            let moved = serde_json::from_slice::<serde_json::Value>(&bytes)
                .context("reading the saved login")
                .and_then(|plain| write_with(Some(&cipher), path, &plain));
            if let Err(e) = moved {
                tracing::warn!("encrypting {}: {e:#}", path.display());
            }
        }
        // Earlier versions could leave these files readable by everyone.
        None => restrict_to_user(path),
    }
    Ok(Some(value))
}

pub(crate) fn write<'a, T: Serialize + ?Sized>(
    storage: impl Into<Storage<'a>>,
    path: &Path,
    value: &T,
    failures: &FailureTracker,
) -> Result<()> {
    let vault = match storage.into() {
        Storage::Skipped => {
            bail!("Cannot write secrets while the system keyring is skipped");
        }
        Storage::Vault(vault) => Some(vault),
        Storage::Plain => None,
    };
    let allow_create = !failures.blocks_key_creation();
    let cipher = vault.and_then(|v| v.cipher_for_write(allow_create));
    if vault.is_some() && cipher.is_none() {
        if !allow_create {
            tracing::warn!(
                "refusing to create a new keyring key while saved logins are locked: saving {} as user-private JSON",
                path.display()
            );
        } else {
            static WARNED: Once = Once::new();
            WARNED.call_once(|| {
                tracing::warn!("no system keyring: saving logins in files only this user can read");
            });
        }
    }
    write_with(cipher.as_ref(), path, value)?;
    failures.clear_path(path);
    Ok(())
}

fn write_with<T: Serialize + ?Sized>(
    cipher: Option<&Aes256Gcm>,
    path: &Path,
    value: &T,
) -> Result<()> {
    let plain = serde_json::to_vec_pretty(value)?;
    let bytes = match cipher {
        Some(cipher) => serde_json::to_vec_pretty(&Sealed::seal(cipher, &plain)?)?,
        None => plain,
    };
    write_private(path, &bytes)
}

/// Write `bytes` atomically, readable only by the user where the platform
/// supports it. The file has those permissions from its first byte, and a
/// fresh name each time so a stale temp file can't pass on looser ones.
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().context("invalid credentials path")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let name = path
        .file_name()
        .context("invalid credentials path")?
        .to_string_lossy();
    let tmp = dir.join(format!(
        "{name}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts
            .open(&tmp)
            .with_context(|| format!("writing {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Only the user may read the file (Unix; Windows profiles are already
/// private to the user).
fn restrict_to_user(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let open = std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0);
        if open
            && let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        {
            tracing::warn!("restricting {}: {e}", path.display());
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}
