//! Files that hold secrets: store logins and private branch passwords.
//!
//! Each file is encrypted with one key kept in the system keyring (Secret
//! Service on Linux, Keychain on macOS, Credential Manager on Windows). The
//! keyring holds a key rather than the logins because Windows limits an
//! entry to about 2.5 KB, which Epic's session and GOG's game tokens exceed.
//!
//! Where there is no keyring the logins stay usable: files are then plain
//! JSON that only the user can read. A plain file is encrypted the next time
//! it is read with a keyring available, which is also how logins saved by
//! earlier versions move over.
//!
//! The keyring is off until [`use_os_keyring`] turns it on. Only the Irori
//! program does, so tests never reach the user's real keyring.

#![forbid(unsafe_code)]

mod file;
mod os_keyring;
mod vault;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::file::FailureTracker;
use crate::vault::Vault;

/// Why a sealed secret file could not be opened in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadableReason {
    /// The OS keyring was locked, unreachable, deferred, or had no usable key.
    LockedOrUnavailable,
    /// The OS keyring returned a valid key, but it could not decrypt the file
    /// (the keyring key changed, or the sealed file is damaged or newer).
    KeyMismatch,
}

/// Snapshot of sealed secret files that failed to open in this run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreadableReport {
    /// Sealed files that could not be opened, paired with the failure reason.
    pub files: Vec<(PathBuf, UnreadableReason)>,
}

impl UnreadableReport {
    /// Whether every attempted secret file opened cleanly.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Whether any file failed because the OS keyring was locked or unavailable.
    pub fn has_locked_or_unavailable(&self) -> bool {
        self.files
            .iter()
            .any(|(_, reason)| *reason == UnreadableReason::LockedOrUnavailable)
    }

    /// Whether any file failed decryption against the key in the OS keyring.
    pub fn has_key_mismatch(&self) -> bool {
        self.files
            .iter()
            .any(|(_, reason)| *reason == UnreadableReason::KeyMismatch)
    }

    /// Primary reason to surface to the user. `LockedOrUnavailable` takes
    /// precedence over `KeyMismatch` when both occurred.
    pub fn primary_reason(&self) -> Option<UnreadableReason> {
        if self.has_locked_or_unavailable() {
            Some(UnreadableReason::LockedOrUnavailable)
        } else if self.has_key_mismatch() {
            Some(UnreadableReason::KeyMismatch)
        } else {
            None
        }
    }
}

/// How long a read or write waits for the keyring. It can be showing the
/// user an unlock prompt, and logins read at start hold the first render.
const KEYRING_WAIT: Duration = Duration::from_secs(30);

enum Mode {
    OsKeyring(Vault),
    Skipped,
}

static MODE: OnceLock<Mode> = OnceLock::new();
static FAILURES: FailureTracker = FailureTracker::new();
static DEFER_PROMPT: AtomicBool = AtomicBool::new(false);

fn storage() -> file::Storage<'static> {
    match MODE.get() {
        Some(Mode::OsKeyring(vault)) => file::Storage::Vault(vault),
        Some(Mode::Skipped) => file::Storage::Skipped,
        None => file::Storage::Plain,
    }
}

/// Defer interactive keyring unlock prompts during boot (used by Linux
/// standalone `--session` autologin so `gcr-prompter` never freezes input over
/// gamescope on startup). Sealed reads fail fast when locked until
/// [`retry_unlock`] is triggered explicitly by the user.
pub fn defer_interactive_unlock() {
    DEFER_PROMPT.store(true, Ordering::Relaxed);
}

/// Whether interactive keyring unlock prompts are currently deferred.
pub fn interactive_unlock_deferred() -> bool {
    DEFER_PROMPT.load(Ordering::Relaxed)
}

/// Encrypt secrets with a key from the system keyring from now on. Nothing
/// touches the keyring until the first secret is read or written.
pub fn use_os_keyring() {
    let _ = MODE.set(Mode::OsKeyring(Vault::new(
        Box::new(os_keyring::OsKeyring),
        KEYRING_WAIT,
    )));
}

/// Skip the system keyring for read-only command-line runs. Sealed files read
/// as `Ok(None)` without touching the keyring, plain files remain readable
/// without rewriting them, and writes fail closed instead of downgrading
/// secrets to plaintext.
pub fn skip_os_keyring() {
    let _ = MODE.set(Mode::Skipped);
}

/// Whether the system keyring was intentionally skipped for this run.
pub fn keyring_skipped() -> bool {
    matches!(MODE.get(), Some(Mode::Skipped))
}

/// Read and decode a secret file; `Ok(None)` when it does not exist (or when
/// it is sealed and [`skip_os_keyring`] is active).
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    file::read(storage(), path, &FAILURES)
}

/// [`read_json`] for callers that treat an unreadable file as a missing one.
/// The failure is logged.
pub fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    read_json(path)
        .map_err(|e| tracing::warn!("{e:#}"))
        .ok()
        .flatten()
}

/// Encode and atomically replace a secret file, readable by the user only.
pub fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    file::write(storage(), path, value, &FAILURES)
}

/// Whether a saved secret could not be opened in this run, so the user looks
/// logged out: the keyring is locked or gone, or its key has changed.
pub fn unreadable_logins() -> bool {
    FAILURES.has_any()
}

/// Structured details of every saved secret file that could not be opened in
/// this run, distinguishing a locked/unavailable keyring from a key mismatch.
pub fn unreadable_report() -> UnreadableReport {
    FAILURES.report()
}

/// Primary reason saved secrets could not be opened in this run, if any.
pub fn unreadable_reason() -> Option<UnreadableReason> {
    FAILURES.primary_reason()
}

/// Retry reading the encryption key from the system keyring after a locked or
/// failed attempt, without creating or overwriting a keyring entry.
///
/// Returns `true` when the key is available (or when the OS keyring is not
/// enabled) and clears [`unreadable_logins`] so callers can reload saved files
/// without restarting Irori. Returns `false` if the keyring is skipped, still
/// locked, or missing its key.
pub fn retry_unlock() -> bool {
    let unlocked = match MODE.get() {
        Some(Mode::OsKeyring(vault)) => vault.retry_for_read().is_some(),
        Some(Mode::Skipped) => false,
        None => true,
    };
    if unlocked {
        DEFER_PROMPT.store(false, Ordering::Relaxed);
        FAILURES.clear_all();
    }
    unlocked
}

/// Generate 32 cryptographically random bytes from the operating system CSPRNG.
pub fn random_bytes_32() -> [u8; 32] {
    use aes_gcm::aead::Generate as _;
    let key = aes_gcm::Key::<aes_gcm::Aes256Gcm>::generate();
    let mut out = [0u8; 32];
    out.copy_from_slice(&key);
    out
}
