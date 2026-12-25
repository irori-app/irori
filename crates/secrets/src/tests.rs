use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use keyring_core::Error as KeyringError;
use serde_json::{Value, json};

use crate::UnreadableReason;
use crate::file::{self, FailureTracker};
use crate::os_keyring;
use crate::vault::{Keyring, Vault};

const WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<String>>>);

impl Keyring for Memory {
    fn get(&self) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn set(&self, key: &str) -> Result<()> {
        *self.0.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

struct Broken;

impl Keyring for Broken {
    fn get(&self) -> Result<Option<String>> {
        bail!("no Secret Service")
    }

    fn set(&self, _: &str) -> Result<()> {
        bail!("no Secret Service")
    }
}

fn vault(keyring: impl Keyring) -> Vault {
    Vault::new(Box::new(keyring), WAIT)
}

fn temp() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stores/session.json");
    (dir, path)
}

fn read(vault: Option<&Vault>, path: &Path) -> Result<Option<Value>> {
    file::read(vault, path, &FailureTracker::new())
}

fn write<T: serde::Serialize + ?Sized>(
    vault: Option<&Vault>,
    path: &Path,
    value: &T,
) -> Result<()> {
    file::write(vault, path, value, &FailureTracker::new())
}

fn on_disk(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_missing_file_is_none() {
    let (_dir, path) = temp();
    assert!(
        read(Some(&vault(Memory::default())), &path)
            .unwrap()
            .is_none()
    );
}

#[test]
fn encrypts_with_a_key_from_the_keyring() {
    let (_dir, path) = temp();
    let keyring = Memory::default();
    let vault = vault(keyring.clone());
    write(Some(&vault), &path, &json!({"token": "hunter2"})).unwrap();

    assert!(!on_disk(&path).contains("hunter2"));
    assert!(keyring.0.lock().unwrap().is_some());
    assert_eq!(
        read(Some(&vault), &path).unwrap(),
        Some(json!({"token": "hunter2"}))
    );
    #[cfg(unix)]
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn a_new_run_opens_what_the_last_one_wrote() {
    let (_dir, path) = temp();
    let keyring = Memory::default();
    write(Some(&vault(keyring.clone())), &path, &json!({"a": 1})).unwrap();
    assert_eq!(
        read(Some(&vault(keyring)), &path).unwrap(),
        Some(json!({"a": 1}))
    );
}

#[test]
fn encrypting_twice_never_repeats_the_output() {
    let (_dir, path) = temp();
    let vault = vault(Memory::default());
    write(Some(&vault), &path, &json!({"a": 1})).unwrap();
    let first = on_disk(&path);
    write(Some(&vault), &path, &json!({"a": 1})).unwrap();
    assert_ne!(first, on_disk(&path));
}

#[test]
fn leaves_no_temp_files() {
    let (dir, path) = temp();
    write(Some(&vault(Memory::default())), &path, &json!(1)).unwrap();
    let names = std::fs::read_dir(dir.path().join("stores"))
        .unwrap()
        .count();
    assert_eq!(names, 1);
}

#[test]
fn logins_from_earlier_versions_are_encrypted_when_read() {
    let (_dir, path) = temp();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"token": "hunter2"}"#).unwrap();
    let vault = vault(Memory::default());

    assert_eq!(
        read(Some(&vault), &path).unwrap(),
        Some(json!({"token": "hunter2"}))
    );
    assert!(!on_disk(&path).contains("hunter2"));
    assert_eq!(
        read(Some(&vault), &path).unwrap(),
        Some(json!({"token": "hunter2"}))
    );
}

#[test]
fn without_a_keyring_files_stay_plain_and_private() {
    let (_dir, path) = temp();
    let vault = vault(Broken);
    write(Some(&vault), &path, &json!({"token": "x"})).unwrap();
    assert!(on_disk(&path).contains("token"));
    assert_eq!(
        read(Some(&vault), &path).unwrap(),
        Some(json!({"token": "x"}))
    );
    #[cfg(unix)]
    assert_eq!(mode(&path), 0o600);
}

#[cfg(unix)]
#[test]
fn reading_tightens_a_file_everyone_could_read() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_dir, path) = temp();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"token": "x"}"#).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    read(None, &path).unwrap();
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn a_locked_keyring_keeps_the_file_and_says_so() {
    let (_dir, path) = temp();
    write(Some(&vault(Memory::default())), &path, &json!({"a": 1})).unwrap();
    let before = on_disk(&path);
    let failures = FailureTracker::new();

    let read: Result<Option<Value>> = file::read(Some(&vault(Broken)), &path, &failures);

    assert!(format!("{:#}", read.unwrap_err()).contains("keyring"));
    assert!(failures.has_any());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::LockedOrUnavailable)
    );
    assert_eq!(
        failures.report().files,
        vec![(path.clone(), UnreadableReason::LockedOrUnavailable)]
    );
    assert_eq!(before, on_disk(&path));
}

#[test]
fn another_key_cannot_open_the_file() {
    let (_dir, path) = temp();
    write(Some(&vault(Memory::default())), &path, &json!({"a": 1})).unwrap();
    let before = on_disk(&path);
    let failures = FailureTracker::new();

    // Seed a different valid key in the second keyring so decryption fails
    // with KeyMismatch instead of NoKey.
    let other_keyring = Memory::default();
    let other_vault = vault(other_keyring);
    assert!(other_vault.cipher_for_write(true).is_some());

    let read: Result<Option<Value>> = file::read(Some(&other_vault), &path, &failures);

    assert!(read.is_err());
    assert!(failures.has_any());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::KeyMismatch)
    );
    assert_eq!(
        failures.report().files,
        vec![(path.clone(), UnreadableReason::KeyMismatch)]
    );
    assert_eq!(before, on_disk(&path));
}

#[test]
fn a_changed_file_is_refused() {
    let (_dir, path) = temp();
    let vault = vault(Memory::default());
    write(Some(&vault), &path, &json!({"a": 1})).unwrap();
    let mut sealed: Value = serde_json::from_str(&on_disk(&path)).unwrap();
    sealed["data"] = json!("AAAAAAAAAAAAAAAAAAAAAAAA");
    std::fs::write(&path, sealed.to_string()).unwrap();
    assert!(read(Some(&vault), &path).is_err());
}

#[test]
fn a_file_from_a_newer_version_is_refused() {
    let (_dir, path) = temp();
    let vault = vault(Memory::default());
    write(Some(&vault), &path, &json!({"a": 1})).unwrap();
    let mut sealed: Value = serde_json::from_str(&on_disk(&path)).unwrap();
    sealed["irori_sealed"] = json!(2);
    std::fs::write(&path, sealed.to_string()).unwrap();
    assert!(format!("{:#}", read(Some(&vault), &path).unwrap_err()).contains("newer"));
}

#[test]
fn a_stored_value_that_is_no_key_is_never_overwritten_on_write() {
    let (_dir, path) = temp();
    let keyring = Memory(Arc::new(Mutex::new(Some("not a key".into()))));
    let recording = RecordingKeyring::new(keyring.clone());
    let vault = vault(recording.clone());
    write(Some(&vault), &path, &json!({"a": 1})).unwrap();
    assert_eq!(recording.set_count(), 0);
    assert_eq!(keyring.0.lock().unwrap().as_deref(), Some("not a key"));
    // Falls back to user-private plaintext without destroying the keyring entry.
    assert_eq!(read(Some(&vault), &path).unwrap(), Some(json!({"a": 1})));
}

/// A keyring waiting for the user to answer an unlock prompt.
struct Prompting {
    answer: Mutex<mpsc::Receiver<()>>,
    inner: Memory,
}

impl Keyring for Prompting {
    fn get(&self) -> Result<Option<String>> {
        let _ = self.answer.lock().unwrap().recv();
        self.inner.get()
    }

    fn set(&self, key: &str) -> Result<()> {
        self.inner.set(key)
    }
}

#[test]
fn a_prompt_does_not_hold_callers_and_the_key_arrives_after_it() {
    let (tx, rx) = mpsc::channel();
    let vault = Vault::new(
        Box::new(Prompting {
            answer: Mutex::new(rx),
            inner: Memory::default(),
        }),
        Duration::from_millis(20),
    );
    assert!(vault.cipher_for_write(true).is_none());

    tx.send(()).unwrap();
    tx.send(()).unwrap();
    let deadline = Instant::now() + WAIT;
    while vault.cipher_for_write(true).is_none() {
        assert!(Instant::now() < deadline);
    }
}

#[test]
fn asks_the_keyring_once_per_run() {
    #[derive(Default)]
    struct Counting(Arc<Mutex<u32>>);
    impl Keyring for Counting {
        fn get(&self) -> Result<Option<String>> {
            *self.0.lock().unwrap() += 1;
            bail!("locked")
        }
        fn set(&self, _: &str) -> Result<()> {
            bail!("locked")
        }
    }
    let calls = Arc::new(Mutex::new(0));
    let vault = vault(Counting(calls.clone()));
    assert!(vault.cipher_for_read().is_none());
    assert!(vault.cipher_for_read().is_none());
    assert_eq!(*calls.lock().unwrap(), 1);
}

#[derive(Clone)]
struct RecordingKeyring {
    inner: Memory,
    sets: Arc<AtomicUsize>,
    locked_as_none: Arc<AtomicBool>,
    locked_error: Arc<Mutex<Option<String>>>,
}

impl RecordingKeyring {
    fn new(inner: Memory) -> Self {
        Self {
            inner,
            sets: Arc::new(AtomicUsize::new(0)),
            locked_as_none: Arc::new(AtomicBool::new(false)),
            locked_error: Arc::new(Mutex::new(None)),
        }
    }

    fn set_count(&self) -> usize {
        self.sets.load(Ordering::SeqCst)
    }
}

impl Keyring for RecordingKeyring {
    fn get(&self) -> Result<Option<String>> {
        if let Some(msg) = self.locked_error.lock().unwrap().as_ref() {
            bail!("{msg}");
        }
        if self.locked_as_none.load(Ordering::SeqCst) {
            return Ok(None);
        }
        self.inner.get()
    }

    fn set(&self, key: &str) -> Result<()> {
        self.sets.fetch_add(1, Ordering::SeqCst);
        self.inner.set(key)
    }
}

#[test]
fn reading_sealed_file_when_keyring_returns_none_never_calls_set() {
    let (_dir, path) = temp();
    let stored = Memory::default();
    write(
        Some(&vault(stored.clone())),
        &path,
        &json!({"token": "original"}),
    )
    .unwrap();
    let original_key = stored.0.lock().unwrap().clone();
    let before = on_disk(&path);

    // Simulate oo7-daemon returning empty search (NoEntry -> Ok(None)) while locked.
    let recording = RecordingKeyring::new(stored.clone());
    recording.locked_as_none.store(true, Ordering::SeqCst);
    let read_vault = vault(recording.clone());
    let failures = FailureTracker::new();

    let result: Result<Option<Value>> = file::read(Some(&read_vault), &path, &failures);
    assert!(result.is_err());
    assert!(failures.has_any());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::LockedOrUnavailable)
    );
    assert_eq!(recording.set_count(), 0);
    assert_eq!(stored.0.lock().unwrap().clone(), original_key);
    assert_eq!(before, on_disk(&path));
}

#[test]
fn reading_sealed_file_on_format_encoding_or_ambiguous_errors_never_calls_set() {
    let (_dir, path) = temp();
    let stored = Memory::default();
    write(
        Some(&vault(stored.clone())),
        &path,
        &json!({"token": "secret"}),
    )
    .unwrap();
    let original_key = stored.0.lock().unwrap().clone();

    struct MappedErrorKeyring {
        kind: &'static str,
        sets: Arc<AtomicUsize>,
    }

    impl Keyring for MappedErrorKeyring {
        fn get(&self) -> Result<Option<String>> {
            let res: keyring_core::Result<String> = match self.kind {
                "bad_encoding" => Err(KeyringError::BadEncoding(vec![0xff, 0xfe])),
                "bad_format" => Err(KeyringError::BadDataFormat(
                    vec![1, 2, 3],
                    Box::new(std::io::Error::other("corrupt secret")),
                )),
                "ambiguous" => Err(KeyringError::Ambiguous(Vec::new())),
                _ => Ok("not-a-valid-base64-key".into()),
            };
            os_keyring::map_get_result(res)
        }

        fn set(&self, _: &str) -> Result<()> {
            self.sets.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    for kind in ["bad_encoding", "bad_format", "ambiguous", "invalid_key"] {
        let sets = Arc::new(AtomicUsize::new(0));
        let read_vault = vault(MappedErrorKeyring {
            kind,
            sets: sets.clone(),
        });
        let failures = FailureTracker::new();
        let result: Result<Option<Value>> = file::read(Some(&read_vault), &path, &failures);
        assert!(result.is_err(), "{kind}: read should fail");
        assert!(failures.has_any(), "{kind}: marks unreadable");
        assert_eq!(
            sets.load(Ordering::SeqCst),
            0,
            "{kind}: read must never call set()"
        );
    }

    assert_eq!(stored.0.lock().unwrap().clone(), original_key);
}

#[test]
fn map_get_result_only_treats_no_entry_as_none() {
    assert_eq!(
        os_keyring::map_get_result(Ok("abc".into())).unwrap(),
        Some("abc".into())
    );
    assert_eq!(
        os_keyring::map_get_result(Err(KeyringError::NoEntry)).unwrap(),
        None
    );
    assert!(os_keyring::map_get_result(Err(KeyringError::BadEncoding(vec![0xff]))).is_err());
    assert!(
        os_keyring::map_get_result(Err(KeyringError::BadDataFormat(
            vec![0],
            Box::new(std::io::Error::other("bad format")),
        )))
        .is_err()
    );
    assert!(os_keyring::map_get_result(Err(KeyringError::Ambiguous(Vec::new()))).is_err());
}

#[test]
fn retrying_after_keyring_unlocks_decrypts_original_sealed_payload() {
    let (_dir, path) = temp();
    let stored = Memory::default();
    let payload = json!({"token": "hunter2", "account": "alice"});
    write(Some(&vault(stored.clone())), &path, &payload).unwrap();

    // Case 1: keyring first returns an error (locked collection / dismissed prompt).
    let locked_err = RecordingKeyring::new(stored.clone());
    *locked_err.locked_error.lock().unwrap() = Some("collection locked".into());
    let v1 = vault(locked_err.clone());
    let failures = FailureTracker::new();
    assert!(file::read::<Value>(Some(&v1), &path, &failures).is_err());
    assert!(failures.has_any());
    assert_eq!(locked_err.set_count(), 0);

    // User unlocks the keyring and retries without restarting.
    *locked_err.locked_error.lock().unwrap() = None;
    assert!(v1.retry_for_read().is_some());
    failures.clear_all();
    assert_eq!(
        file::read::<Value>(Some(&v1), &path, &failures).unwrap(),
        Some(payload.clone())
    );
    assert!(!failures.has_any());
    assert_eq!(locked_err.set_count(), 0);

    // Case 2: keyring first returns Ok(None) (e.g. locked oo7 returning empty search).
    let locked_none = RecordingKeyring::new(stored);
    locked_none.locked_as_none.store(true, Ordering::SeqCst);
    let v2 = vault(locked_none.clone());
    assert!(file::read::<Value>(Some(&v2), &path, &failures).is_err());
    assert!(failures.has_any());
    assert_eq!(locked_none.set_count(), 0);

    locked_none.locked_as_none.store(false, Ordering::SeqCst);
    assert!(v2.retry_for_read().is_some());
    failures.clear_all();
    assert_eq!(
        file::read::<Value>(Some(&v2), &path, &failures).unwrap(),
        Some(payload)
    );
    assert!(!failures.has_any());
    assert_eq!(locked_none.set_count(), 0);
}

#[test]
fn plain_file_read_does_not_create_key_after_sealed_read_failed() {
    let (dir, sealed_path) = temp();
    let plain_path = dir.path().join("stores/legacy.json");
    let stored = Memory::default();
    write(
        Some(&vault(stored.clone())),
        &sealed_path,
        &json!({"token": "sealed"}),
    )
    .unwrap();
    std::fs::write(&plain_path, r#"{"token": "legacy"}"#).unwrap();

    let recording = RecordingKeyring::new(stored);
    recording.locked_as_none.store(true, Ordering::SeqCst);
    let read_vault = vault(recording.clone());
    let failures = FailureTracker::new();

    assert!(file::read::<Value>(Some(&read_vault), &sealed_path, &failures).is_err());
    assert!(failures.has_any());
    assert_eq!(
        file::read::<Value>(Some(&read_vault), &plain_path, &failures).unwrap(),
        Some(json!({"token": "legacy"}))
    );
    assert_eq!(recording.set_count(), 0);
}

/// Reaches the real keyring, so it needs an opt-in and a keyring to spare:
/// `dbus-run-session` with a throwaway `gnome-keyring-daemon` on Linux.
#[test]
#[ignore]
fn os_keyring_round_trip() {
    if std::env::var_os("IRORI_KEYRING_SMOKE").is_none() {
        return;
    }
    let (_dir, path) = temp();
    let first = Vault::new(Box::new(crate::os_keyring::OsKeyring), WAIT);
    write(Some(&first), &path, &json!({"token": "hunter2"})).unwrap();
    assert!(!on_disk(&path).contains("hunter2"));

    let next_run = Vault::new(Box::new(crate::os_keyring::OsKeyring), WAIT);
    assert_eq!(
        read(Some(&next_run), &path).unwrap(),
        Some(json!({"token": "hunter2"}))
    );
}

#[test]
fn skipped_keyring_reads_sealed_as_none_keeps_plain_and_refuses_writes() {
    let (dir, sealed_path) = temp();
    let plain_path = dir.path().join("stores/plain.json");
    let new_path = dir.path().join("stores/new.json");

    let key = Memory::default();
    write(Some(&vault(key)), &sealed_path, &json!({"token": "sealed"})).unwrap();
    let sealed_before = on_disk(&sealed_path);
    std::fs::write(&plain_path, r#"{"token": "plain"}"#).unwrap();

    let failures = FailureTracker::new();
    assert_eq!(
        file::read::<Value>(file::Storage::Skipped, &sealed_path, &failures).unwrap(),
        None
    );
    assert!(!failures.has_any());
    assert_eq!(on_disk(&sealed_path), sealed_before);

    assert_eq!(
        file::read::<Value>(file::Storage::Skipped, &plain_path, &failures).unwrap(),
        Some(json!({"token": "plain"}))
    );
    assert_eq!(on_disk(&plain_path), r#"{"token": "plain"}"#);

    assert!(
        file::write(
            file::Storage::Skipped,
            &new_path,
            &json!({"a": 1}),
            &failures
        )
        .is_err()
    );
    assert!(!new_path.exists());
    assert!(
        file::write(
            file::Storage::Skipped,
            &sealed_path,
            &json!({"a": 1}),
            &failures
        )
        .is_err()
    );
    assert_eq!(on_disk(&sealed_path), sealed_before);
}

#[test]
fn random_bytes_32_produces_distinct_nonzero_entropy() {
    let a = crate::random_bytes_32();
    let b = crate::random_bytes_32();
    assert_ne!(a, [0u8; 32]);
    assert_ne!(b, [0u8; 32]);
    assert_ne!(a, b);
}

#[test]
fn opens_frozen_pre_migration_sealed_v1_envelope() {
    let (_dir, path) = temp();
    let stored = Memory::default();
    stored
        .set("QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=")
        .unwrap();
    let sealed_json = json!({
        "irori_sealed": 1,
        "nonce": "JCQkJCQkJCQkJCQk",
        "data": "bpvkYcuyqVVDhgCQnRD11AOBVh6b3WFAw8GvKDOxxT8IK3GnHCfJc6AoxJVojoDz1NBkNbL34OHYOrmRdP21VqltVPjaCPo="
    });
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_vec_pretty(&sealed_json).unwrap()).unwrap();

    let got: Option<Value> = read(Some(&vault(stored)), &path).unwrap();
    assert_eq!(
        got,
        Some(json!({"token": "frozen-v1-secret", "account": "alice"}))
    );
}

struct LockedUntilPrompt {
    key: String,
    unlocked: AtomicBool,
    prompt_calls: AtomicUsize,
}

impl Keyring for LockedUntilPrompt {
    fn get(&self) -> Result<Option<String>> {
        self.get_with_prompt(true)
    }

    fn set(&self, _key: &str) -> Result<()> {
        Ok(())
    }

    fn get_with_prompt(&self, allow_prompt: bool) -> Result<Option<String>> {
        if self.unlocked.load(Ordering::SeqCst) {
            return Ok(Some(self.key.clone()));
        }
        if !allow_prompt {
            bail!("locked and interactive unlock deferred");
        }
        self.prompt_calls.fetch_add(1, Ordering::SeqCst);
        self.unlocked.store(true, Ordering::SeqCst);
        Ok(Some(self.key.clone()))
    }
}

#[test]
fn deferred_interactive_unlock_fails_without_prompt_and_retry_unlocks() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let key = STANDARD.encode([0x42u8; 32]);
    let mock = Arc::new(LockedUntilPrompt {
        key,
        unlocked: AtomicBool::new(false),
        prompt_calls: AtomicUsize::new(0),
    });

    struct Wrapper(Arc<LockedUntilPrompt>);
    impl Keyring for Wrapper {
        fn get(&self) -> Result<Option<String>> {
            self.0.get()
        }
        fn set(&self, key: &str) -> Result<()> {
            self.0.set(key)
        }
        fn get_with_prompt(&self, allow_prompt: bool) -> Result<Option<String>> {
            self.0.get_with_prompt(allow_prompt)
        }
    }

    let v = Vault::new(Box::new(Wrapper(mock.clone())), WAIT);

    // Boot-time read with allow_prompt = false fails without prompting.
    assert!(v.cipher_for_read_with_prompt(false).is_none());
    assert_eq!(mock.prompt_calls.load(Ordering::SeqCst), 0);

    // Explicit user retry re-enables interactive prompt and succeeds.
    assert!(v.retry_for_read().is_some());
    assert_eq!(mock.prompt_calls.load(Ordering::SeqCst), 1);
    assert!(mock.unlocked.load(Ordering::SeqCst));
}

#[test]
fn retry_for_read_invalidates_cached_ready_cipher_after_key_mismatch() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let (_dir, path) = temp();
    let key1 = STANDARD.encode([0x11u8; 32]);
    let key2 = STANDARD.encode([0x22u8; 32]);
    let keyring = Memory(Arc::new(Mutex::new(Some(key1.clone()))));
    let payload = json!({"token": "original-login"});
    write(Some(&vault(keyring.clone())), &path, &payload).unwrap();

    // Start a fresh run where the keyring initially serves a different key.
    *keyring.0.lock().unwrap() = Some(key2);
    let read_vault = vault(keyring.clone());
    let failures = FailureTracker::new();
    assert!(file::read::<Value>(Some(&read_vault), &path, &failures).is_err());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::KeyMismatch)
    );

    // User restores the original key in the OS keyring and clicks Retry.
    *keyring.0.lock().unwrap() = Some(key1);
    assert!(read_vault.retry_for_read().is_some());
    failures.clear_all();
    assert_eq!(
        file::read::<Value>(Some(&read_vault), &path, &failures).unwrap(),
        Some(payload)
    );
    assert!(!failures.has_any());
}

#[test]
fn write_does_not_generate_key_in_no_key_state_after_locked_read_failure() {
    let (dir, sealed_a) = temp();
    let other_b = dir.path().join("stores/other.json");
    let third_c = dir.path().join("stores/third.json");

    let stored = Memory::default();
    write(
        Some(&vault(stored.clone())),
        &sealed_a,
        &json!({"token": "sealed-a"}),
    )
    .unwrap();
    let original_key = stored.0.lock().unwrap().clone();

    let recording = RecordingKeyring::new(stored.clone());
    recording.locked_as_none.store(true, Ordering::SeqCst);
    let v = vault(recording.clone());
    let failures = FailureTracker::new();

    // Sealed read fails because locked daemon returned Ok(None) -> KeyState::NoKey.
    assert!(file::read::<Value>(Some(&v), &sealed_a, &failures).is_err());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::LockedOrUnavailable)
    );
    assert!(failures.blocks_key_creation());

    // Writing another secret must not auto-generate a new keyring key.
    file::write(Some(&v), &other_b, &json!({"token": "b"}), &failures).unwrap();
    assert_eq!(recording.set_count(), 0);
    assert_eq!(stored.0.lock().unwrap().clone(), original_key);

    // Even overwriting the failed path keeps blocking key creation until unlock.
    file::write(Some(&v), &sealed_a, &json!({"token": "new-a"}), &failures).unwrap();
    file::write(Some(&v), &third_c, &json!({"token": "c"}), &failures).unwrap();
    assert_eq!(recording.set_count(), 0);
    assert_eq!(stored.0.lock().unwrap().clone(), original_key);
}

#[test]
fn write_allows_sealing_with_ready_key_after_key_mismatch() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let (_dir, path) = temp();
    let key1 = STANDARD.encode([0x31u8; 32]);
    let key2 = STANDARD.encode([0x32u8; 32]);
    let keyring1 = Memory(Arc::new(Mutex::new(Some(key1))));
    write(Some(&vault(keyring1)), &path, &json!({"token": "old"})).unwrap();

    // New run has key2 in the keyring -> KeyMismatch on read, KeyState::Ready(key2).
    let keyring2 = Memory(Arc::new(Mutex::new(Some(key2))));
    let v2 = vault(keyring2);
    let failures = FailureTracker::new();
    assert!(file::read::<Value>(Some(&v2), &path, &failures).is_err());
    assert_eq!(
        failures.primary_reason(),
        Some(UnreadableReason::KeyMismatch)
    );
    assert!(!failures.blocks_key_creation());

    // User explicitly re-logs in: write seals with key2 and clears the path failure.
    file::write(Some(&v2), &path, &json!({"token": "relogged"}), &failures).unwrap();
    assert!(!on_disk(&path).contains("relogged"));
    assert!(!failures.has_any());
    assert_eq!(
        file::read::<Value>(Some(&v2), &path, &failures).unwrap(),
        Some(json!({"token": "relogged"}))
    );
}

#[test]
fn failure_tracker_records_paths_and_prioritizes_locked_over_mismatch() {
    let tracker = FailureTracker::new();
    let p_mismatch = PathBuf::from("/tmp/a-mismatch.json");
    let p_locked = PathBuf::from("/tmp/b-locked.json");

    tracker.record(&p_mismatch, UnreadableReason::KeyMismatch);
    assert_eq!(
        tracker.primary_reason(),
        Some(UnreadableReason::KeyMismatch)
    );
    assert!(tracker.report().has_key_mismatch());
    assert!(!tracker.report().has_locked_or_unavailable());

    tracker.record(&p_locked, UnreadableReason::LockedOrUnavailable);
    assert_eq!(
        tracker.primary_reason(),
        Some(UnreadableReason::LockedOrUnavailable)
    );
    assert_eq!(
        tracker.report().files,
        vec![
            (p_mismatch.clone(), UnreadableReason::KeyMismatch),
            (p_locked.clone(), UnreadableReason::LockedOrUnavailable),
        ]
    );

    tracker.clear_path(&p_locked);
    assert_eq!(
        tracker.primary_reason(),
        Some(UnreadableReason::KeyMismatch)
    );
    assert!(tracker.blocks_key_creation());

    tracker.clear_all();
    assert!(!tracker.has_any());
    assert!(!tracker.blocks_key_creation());
    assert_eq!(tracker.primary_reason(), None);
}

mod linux_collection_tests {
    use super::*;
    use crate::os_keyring::linux_collections::{
        CollectionHandle, CollectionService, DefaultCollection, read_with_unlock,
        unlock_before_access,
    };

    #[derive(Clone)]
    struct MockCol {
        id: String,
        locked: Arc<AtomicBool>,
        unlock_succeeds: bool,
        unlock_calls: Arc<AtomicUsize>,
    }

    impl MockCol {
        fn new(id: &str, locked: bool, unlock_succeeds: bool) -> Self {
            Self {
                id: id.into(),
                locked: Arc::new(AtomicBool::new(locked)),
                unlock_succeeds,
                unlock_calls: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn calls(&self) -> usize {
            self.unlock_calls.load(Ordering::SeqCst)
        }
    }

    impl CollectionHandle for MockCol {
        fn id(&self) -> String {
            self.id.clone()
        }

        fn is_locked(&self) -> Result<bool> {
            Ok(self.locked.load(Ordering::SeqCst))
        }

        fn unlock(&self) -> Result<()> {
            self.unlock_calls.fetch_add(1, Ordering::SeqCst);
            if self.unlock_succeeds {
                self.locked.store(false, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    struct MockService {
        default: Option<MockCol>,
        all: Vec<MockCol>,
    }

    impl CollectionService for MockService {
        type Collection = MockCol;

        fn default_collection(&self) -> Result<DefaultCollection<Self::Collection>> {
            Ok(match &self.default {
                Some(c) => DefaultCollection::Found(c.clone()),
                None => DefaultCollection::Missing,
            })
        }

        fn all_collections(&self) -> Result<Vec<Self::Collection>> {
            Ok(self.all.clone())
        }
    }

    #[test]
    fn missing_default_with_no_collections_is_ok() {
        let svc = MockService {
            default: None,
            all: Vec::new(),
        };
        assert!(unlock_before_access(&svc, false).is_ok());
        assert!(unlock_before_access(&svc, true).is_ok());
    }

    #[test]
    fn missing_default_with_locked_collection_refuses_deferred_and_unlocks_when_allowed() {
        let login = MockCol::new("/collection/login", true, true);
        let svc = MockService {
            default: None,
            all: vec![login.clone()],
        };

        // Deferred prompt must fail instead of treating NoResult as safe.
        assert!(unlock_before_access(&svc, false).is_err());
        assert_eq!(login.calls(), 0);
        assert!(login.is_locked().unwrap());

        // Interactive retry unlocks the non-default collection.
        assert!(unlock_before_access(&svc, true).is_ok());
        assert_eq!(login.calls(), 1);
        assert!(!login.is_locked().unwrap());
    }

    #[test]
    fn missing_default_fails_when_locked_collection_remains_locked() {
        let login = MockCol::new("/collection/login", true, false);
        let svc = MockService {
            default: None,
            all: vec![login.clone()],
        };
        assert!(unlock_before_access(&svc, true).is_err());
        assert_eq!(login.calls(), 1);
    }

    #[test]
    fn locked_default_unlocks_default_and_non_default_locked_collections() {
        let default = MockCol::new("/collection/default", true, true);
        let other = MockCol::new("/collection/login", true, true);
        let svc = MockService {
            default: Some(default.clone()),
            all: vec![default.clone(), other.clone()],
        };

        assert!(unlock_before_access(&svc, false).is_err());
        assert_eq!(default.calls(), 0);
        assert_eq!(other.calls(), 0);

        assert!(unlock_before_access(&svc, true).is_ok());
        assert_eq!(default.calls(), 1);
        assert_eq!(other.calls(), 1);
        assert!(!default.is_locked().unwrap());
        assert!(!other.is_locked().unwrap());
    }

    #[test]
    fn unlocked_default_with_missing_key_unlocks_non_default_and_retries() {
        let default = MockCol::new("/collection/default", false, true);
        let other = MockCol::new("/collection/login", true, true);
        let svc = MockService {
            default: Some(default.clone()),
            all: vec![default, other.clone()],
        };

        // Deferred prompt refuses to treat NoEntry as genuinely empty while another collection is locked.
        let deferred = read_with_unlock(&svc, false, || Ok(None));
        assert!(deferred.is_err());
        assert_eq!(other.calls(), 0);

        // Prompt allowed unlocks the non-default collection and re-reads the key.
        let other_for_read = other.clone();
        let got = read_with_unlock(&svc, true, || {
            if !other_for_read.is_locked().unwrap() {
                Ok(Some("found-key".into()))
            } else {
                Ok(None)
            }
        })
        .unwrap();
        assert_eq!(got.as_deref(), Some("found-key"));
        assert_eq!(other.calls(), 1);
    }

    #[test]
    fn unlocked_default_with_existing_key_does_not_unlock_unrelated_collections() {
        let default = MockCol::new("/collection/default", false, true);
        let other = MockCol::new("/collection/work", true, true);
        let svc = MockService {
            default: Some(default.clone()),
            all: vec![default, other.clone()],
        };

        let got = read_with_unlock(&svc, true, || Ok(Some("default-key".into()))).unwrap();
        assert_eq!(got.as_deref(), Some("default-key"));
        assert_eq!(other.calls(), 0);
        assert!(other.is_locked().unwrap());
    }
}
