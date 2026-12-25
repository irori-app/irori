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

    fn get_with_prompt(&self, _allow_prompt: bool) -> Result<Option<String>> {
        #[cfg(target_os = "linux")]
        {
            linux_get_with_prompt(_allow_prompt)
        }
        #[cfg(not(target_os = "linux"))]
        map_get_result(entry()?.get_password())
    }

    fn set_with_prompt(&self, key: &str, _allow_prompt: bool) -> Result<()> {
        #[cfg(target_os = "linux")]
        unlock_default_collection(_allow_prompt)?;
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

#[cfg(any(target_os = "linux", test))]
pub(crate) mod linux_collections {
    use anyhow::{Context as _, Result, bail};

    pub(crate) enum DefaultCollection<C> {
        Found(C),
        Missing,
    }

    pub(crate) trait CollectionHandle {
        fn id(&self) -> String;
        fn is_locked(&self) -> Result<bool>;
        fn unlock(&self) -> Result<()>;
    }

    pub(crate) trait CollectionService {
        type Collection: CollectionHandle;
        fn default_collection(&self) -> Result<DefaultCollection<Self::Collection>>;
        fn all_collections(&self) -> Result<Vec<Self::Collection>>;
    }

    /// Unlock the `"default"` Secret Service collection before searching, and
    /// inspect all collections whenever `"default"` is missing or locked so
    /// keys stored in non-default collections are visible before `SearchItems`.
    pub(crate) fn unlock_before_access<S: CollectionService>(
        service: &S,
        allow_prompt: bool,
    ) -> Result<()> {
        match service.default_collection()? {
            DefaultCollection::Found(default) => {
                if !default
                    .is_locked()
                    .context("checking whether the default keyring collection is locked")?
                {
                    return Ok(());
                }
                if !allow_prompt {
                    bail!("the default keyring collection is locked (interactive unlock deferred)");
                }
                default
                    .unlock()
                    .context("unlocking the default keyring collection")?;
                if default
                    .is_locked()
                    .context("verifying the default keyring collection unlocked")?
                {
                    bail!("the default keyring collection is still locked");
                }
                let default_id = default.id();
                match service.all_collections() {
                    Ok(all) => {
                        for col in all {
                            if col.id() == default_id {
                                continue;
                            }
                            if col.is_locked().unwrap_or(false)
                                && let Err(e) = col.unlock()
                            {
                                tracing::warn!(
                                    "unlocking non-default keyring collection {}: {e:#}",
                                    col.id()
                                );
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("listing non-default keyring collections: {e:#}");
                    }
                }
                Ok(())
            }
            DefaultCollection::Missing => {
                unlock_remaining_locked(service, allow_prompt).map(|_| ())
            }
        }
    }

    /// Inspect all collections and unlock any that are locked.
    ///
    /// Returns `Ok(true)` when at least one locked collection unlocked,
    /// `Ok(false)` when no collections were locked, or `Err` when locked
    /// collections remain locked or interactive prompts are deferred.
    pub(crate) fn unlock_remaining_locked<S: CollectionService>(
        service: &S,
        allow_prompt: bool,
    ) -> Result<bool> {
        let collections = service
            .all_collections()
            .context("listing keyring collections")?;
        let mut saw_locked = false;
        let mut unlocked_any = false;
        let mut last_err: Option<anyhow::Error> = None;

        for col in collections {
            let locked = col
                .is_locked()
                .context("checking whether a keyring collection is locked")?;
            if !locked {
                continue;
            }
            saw_locked = true;
            if !allow_prompt {
                bail!("a keyring collection is locked (interactive unlock deferred)");
            }
            match col.unlock() {
                Ok(()) => match col.is_locked() {
                    Ok(false) => unlocked_any = true,
                    Ok(true) => {
                        tracing::warn!("keyring collection {} remained locked", col.id());
                    }
                    Err(e) => {
                        tracing::warn!("verifying keyring collection {} unlocked: {e:#}", col.id());
                        last_err = Some(e);
                    }
                },
                Err(e) => {
                    tracing::warn!("unlocking keyring collection {}: {e:#}", col.id());
                    last_err = Some(e);
                }
            }
        }

        if !saw_locked {
            return Ok(false);
        }
        if unlocked_any {
            return Ok(true);
        }
        if let Some(err) = last_err {
            return Err(err.context("unlocking keyring collections"));
        }
        bail!("keyring collections are still locked")
    }

    /// Read a key from Secret Service with collection unlock recovery: unlock
    /// before searching, and if `SearchItems` returns `None`, check whether a
    /// non-default collection is still locked and retry once unlocked.
    pub(crate) fn read_with_unlock<S: CollectionService>(
        service: &S,
        allow_prompt: bool,
        mut read_entry: impl FnMut() -> Result<Option<String>>,
    ) -> Result<Option<String>> {
        unlock_before_access(service, allow_prompt)?;
        if let Some(key) = read_entry()? {
            return Ok(Some(key));
        }
        if unlock_remaining_locked(service, allow_prompt)? {
            return read_entry();
        }
        Ok(None)
    }
}

#[cfg(target_os = "linux")]
struct RealSecretService<'a>(&'a secret_service::blocking::SecretService<'a>);

#[cfg(target_os = "linux")]
impl linux_collections::CollectionHandle for secret_service::blocking::Collection<'_> {
    fn id(&self) -> String {
        self.collection_path.as_str().to_string()
    }

    fn is_locked(&self) -> Result<bool> {
        Ok(self.is_locked()?)
    }

    fn unlock(&self) -> Result<()> {
        Ok(self.unlock()?)
    }
}

#[cfg(target_os = "linux")]
impl<'a> linux_collections::CollectionService for RealSecretService<'a> {
    type Collection = secret_service::blocking::Collection<'a>;

    fn default_collection(&self) -> Result<linux_collections::DefaultCollection<Self::Collection>> {
        match self.0.get_default_collection() {
            Ok(collection) => Ok(linux_collections::DefaultCollection::Found(collection)),
            Err(secret_service::Error::NoResult) => {
                Ok(linux_collections::DefaultCollection::Missing)
            }
            Err(e) => Err(e).context("reading the default keyring collection"),
        }
    }

    fn all_collections(&self) -> Result<Vec<Self::Collection>> {
        self.0
            .get_all_collections()
            .context("listing keyring collections")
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
    use secret_service::EncryptionType;
    use secret_service::blocking::SecretService;

    let ss = SecretService::connect(EncryptionType::Dh).context("no Secret Service")?;
    linux_collections::unlock_before_access(&RealSecretService(&ss), allow_prompt)
}

#[cfg(target_os = "linux")]
fn linux_get_with_prompt(allow_prompt: bool) -> Result<Option<String>> {
    use secret_service::EncryptionType;
    use secret_service::blocking::SecretService;

    let ss = SecretService::connect(EncryptionType::Dh).context("no Secret Service")?;
    linux_collections::read_with_unlock(&RealSecretService(&ss), allow_prompt, || {
        map_get_result(entry()?.get_password())
    })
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
