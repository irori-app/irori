//! The keyring of the operating system. Its store is opened per call, so a
//! Secret Service that starts after Irori is found, and only ever on the
//! vault's own thread.

use anyhow::{Context as _, Result};
use keyring_core::Error;
use keyring_core::api::CredentialStoreApi as _;

use crate::vault::Keyring;

const SERVICE: &str = "irori";
const USER: &str = "credentials-key";

pub(crate) struct OsKeyring;

impl Keyring for OsKeyring {
    fn get(&self) -> Result<Option<String>> {
        self.get_with_prompt(true)
    }

    fn set(&self, key: &str) -> Result<()> {
        self.set_with_prompt(key, true)
    }

    fn get_with_prompt(&self, allow_prompt: bool) -> Result<Option<String>> {
        #[cfg(target_os = "linux")]
        unlock_default_collection(allow_prompt)?;
        #[cfg(not(target_os = "linux"))]
        let _ = allow_prompt;
        map_get_result(entry()?.get_password())
    }

    fn set_with_prompt(&self, key: &str, allow_prompt: bool) -> Result<()> {
        #[cfg(target_os = "linux")]
        unlock_default_collection(allow_prompt)?;
        #[cfg(not(target_os = "linux"))]
        let _ = allow_prompt;
        entry()?.set_password(key).context("saving the key")
    }
}

/// Only a genuine `NoEntry` maps to `Ok(None)`. Format, encoding, and ambiguity
/// errors propagate so callers never mistake an unreadable entry for a missing
/// key and overwrite it.
pub(crate) fn map_get_result(result: keyring_core::Result<String>) -> Result<Option<String>> {
    match result {
        Ok(key) => Ok(Some(key)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("reading the key"),
    }
}

/// Unlock the `"default"` Secret Service collection before searching.
///
/// `zbus-secret-service-keyring-store` calls `SearchItems` without unlocking
/// collections first; daemons like `oo7-daemon` return an empty search result
/// for locked collections instead of listing locked items, which otherwise
/// looks like `NoEntry`.
#[cfg(target_os = "linux")]
fn unlock_default_collection(allow_prompt: bool) -> Result<()> {
    use secret_service::blocking::SecretService;
    use secret_service::{EncryptionType, Error as SsError};

    let ss = SecretService::connect(EncryptionType::Dh).context("no Secret Service")?;
    let collection = match ss.get_default_collection() {
        Ok(collection) => collection,
        // No "default" collection alias exists yet (fresh keyring or WSL).
        Err(SsError::NoResult) => return Ok(()),
        Err(e) => return Err(e).context("reading the default keyring collection"),
    };
    if collection
        .is_locked()
        .context("checking whether the default keyring collection is locked")?
    {
        if !allow_prompt {
            anyhow::bail!("the default keyring collection is locked (interactive unlock deferred)");
        }
        collection
            .unlock()
            .context("unlocking the default keyring collection")?;
        if collection
            .is_locked()
            .context("verifying the default keyring collection unlocked")?
        {
            anyhow::bail!("the default keyring collection is still locked");
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn entry() -> Result<keyring_core::Entry> {
    let store = zbus_secret_service_keyring_store::Store::new().context("no Secret Service")?;
    Ok(store.build(SERVICE, USER, None)?)
}

#[cfg(target_os = "macos")]
fn entry() -> Result<keyring_core::Entry> {
    let store = apple_native_keyring_store::keychain::Store::new().context("no Keychain")?;
    Ok(store.build(SERVICE, USER, None)?)
}

#[cfg(windows)]
fn entry() -> Result<keyring_core::Entry> {
    let store = windows_native_keyring_store::Store::new().context("no Credential Manager")?;
    Ok(store.build(SERVICE, USER, None)?)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn entry() -> Result<keyring_core::Entry> {
    anyhow::bail!("no keyring on this platform")
}
