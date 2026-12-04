//! The key that encrypts secret files, fetched once per run from a keyring.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use aes_gcm::aead::{KeyInit as _, OsRng};
use aes_gcm::{Aes256Gcm, Key};
use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Where the key is kept. Calls can block for as long as the user takes to
/// answer an unlock prompt.
pub(crate) trait Keyring: Send + Sync + 'static {
    /// The stored key; `None` when no entry exists yet.
    fn get(&self) -> Result<Option<String>>;
    fn set(&self, key: &str) -> Result<()>;
}

enum KeyState {
    Idle,
    Loading,
    /// Keyring responded cleanly with no stored key yet.
    NoKey,
    /// Keyring was locked, unreachable, or returned an invalid/ambiguous entry.
    Unavailable,
    /// The encryption key for this run.
    Ready(Box<Aes256Gcm>),
}

struct Shared {
    state: Mutex<KeyState>,
    ready: Condvar,
}

pub(crate) struct Vault {
    keyring: Arc<dyn Keyring>,
    shared: Arc<Shared>,
    wait: Duration,
}

impl Vault {
    pub(crate) fn new(keyring: Box<dyn Keyring>, wait: Duration) -> Self {
        Self {
            keyring: Arc::from(keyring),
            shared: Arc::new(Shared {
                state: Mutex::new(KeyState::Idle),
                ready: Condvar::new(),
            }),
            wait,
        }
    }

    /// The existing encryption key for reading a sealed file, or `None` when
    /// it isn't available. Never generates or overwrites a keyring entry.
    pub(crate) fn cipher_for_read(&self) -> Option<Aes256Gcm> {
        self.read_cipher(false)
    }

    /// Retry reading the existing key from the keyring after a previous locked
    /// or failed attempt. Never generates or overwrites a keyring entry.
    pub(crate) fn retry_for_read(&self) -> Option<Aes256Gcm> {
        self.read_cipher(true)
    }

    fn read_cipher(&self, retry: bool) -> Option<Aes256Gcm> {
        let mut state = self.shared.state.lock().ok()?;
        match &*state {
            KeyState::Ready(cipher) => return Some((**cipher).clone()),
            KeyState::NoKey | KeyState::Unavailable if !retry => return None,
            KeyState::Idle | KeyState::NoKey | KeyState::Unavailable => {
                *state = KeyState::Loading;
                self.start_loading(false);
            }
            KeyState::Loading => {}
        }
        self.wait_ready(state)
    }

    /// The encryption key for sealing a file on write, creating one in the
    /// keyring only when the keyring is accessible and holds no key yet.
    pub(crate) fn cipher_for_write(&self) -> Option<Aes256Gcm> {
        let mut state = self.shared.state.lock().ok()?;
        if matches!(*state, KeyState::Loading) {
            let (waited, _) = self
                .shared
                .ready
                .wait_timeout_while(state, self.wait, |s| matches!(s, KeyState::Loading))
                .ok()?;
            state = waited;
        }
        match &*state {
            KeyState::Ready(cipher) => return Some((**cipher).clone()),
            KeyState::Unavailable | KeyState::Loading => return None,
            KeyState::Idle | KeyState::NoKey => {
                *state = KeyState::Loading;
                self.start_loading(true);
            }
        }
        self.wait_ready(state)
    }

    fn wait_ready(&self, state: MutexGuard<'_, KeyState>) -> Option<Aes256Gcm> {
        let (state, _) = self
            .shared
            .ready
            .wait_timeout_while(state, self.wait, |s| matches!(s, KeyState::Loading))
            .ok()?;
        match &*state {
            KeyState::Ready(cipher) => Some((**cipher).clone()),
            _ => None,
        }
    }

    fn start_loading(&self, create: bool) {
        let keyring = self.keyring.clone();
        let shared = self.shared.clone();
        let done = move |next| {
            if let Ok(mut state) = shared.state.lock() {
                *state = next;
            }
            shared.ready.notify_all();
        };
        let finish = done.clone();
        let spawned = std::thread::Builder::new()
            .name("irori-keyring".into())
            .spawn(move || {
                let next = if create {
                    match load_or_create(keyring.as_ref()) {
                        Ok(cipher) => KeyState::Ready(Box::new(cipher)),
                        Err(e) => {
                            tracing::warn!("system keyring: {e:#}");
                            KeyState::Unavailable
                        }
                    }
                } else {
                    load_existing(keyring.as_ref())
                };
                finish(next);
            });
        if let Err(e) = spawned {
            tracing::warn!("system keyring: {e}");
            done(KeyState::Unavailable);
        }
    }
}

fn load_existing(keyring: &dyn Keyring) -> KeyState {
    match keyring.get() {
        Ok(Some(stored)) => match decode(&stored) {
            Some(cipher) => KeyState::Ready(Box::new(cipher)),
            None => {
                tracing::warn!(
                    "system keyring: stored entry is not a valid key; refusing to replace on read"
                );
                KeyState::Unavailable
            }
        },
        Ok(None) => KeyState::NoKey,
        Err(e) => {
            tracing::warn!("system keyring: {e:#}");
            KeyState::Unavailable
        }
    }
}

fn load_or_create(keyring: &dyn Keyring) -> Result<Aes256Gcm> {
    if let Some(cipher) = keyring.get()?.as_deref().and_then(decode) {
        return Ok(cipher);
    }
    let key = Aes256Gcm::generate_key(OsRng);
    keyring.set(&STANDARD.encode(key))?;
    // Another Irori process may have stored its own key at the same moment;
    // everyone has to end up using the one that stayed.
    keyring
        .get()?
        .as_deref()
        .and_then(decode)
        .context("the keyring did not keep the key")
}

/// `None` when the stored value is not a 32-byte base64 AES-256 key. Reads
/// refuse it without overwriting; writes replace it with a fresh key.
fn decode(stored: &str) -> Option<Aes256Gcm> {
    let bytes = STANDARD.decode(stored).ok()?;
    (bytes.len() == 32).then(|| Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&bytes)))
}
