//! Application-level ScreenScraper v2 developer credentials (`devid` / `devpassword`).
//!
//! Resolution order:
//! 1. Optional runtime override saved by the user via `irori-secrets`
//!    (`set_runtime_dev_credentials`).
//! 2. Compile-time override (`IRORI_SCREENSCRAPER_DEVID` /
//!    `IRORI_SCREENSCRAPER_DEVPASSWORD`), used by release CI for key rotation.
//! 3. Obfuscated built-in application key so every distribution channel
//!    (including Flathub and source builds) works out of the box with a free
//!    user account.

use std::sync::RwLock;

use super::types::DevCredentials;

pub const SOFTNAME: &str = "Irori";

const XOR_MASK: u8 = 0x5A;
const EMBEDDED_DEVID: &[u8] = &[
    0x3F, 0x3E, 0x2F, 0x3B, 0x28, 0x3E, 0x35, 0x6B, 0x6F, 0x6A, 0x68,
];
const EMBEDDED_DEVPASSWORD: &[u8] = &[
    0x2B, 0x34, 0x2F, 0x14, 0x6F, 0x39, 0x32, 0x36, 0x0F, 0x6D, 0x0B,
];

static RUNTIME_DEV: RwLock<Option<DevCredentials>> = RwLock::new(None);

fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let decoded: Vec<u8> = bytes.iter().map(|b| b ^ XOR_MASK).collect();
    String::from_utf8(decoded).ok().filter(|s| !s.is_empty())
}

/// Return compile-time (`IRORI_SCREENSCRAPER_*`) or built-in obfuscated developer credentials.
pub fn embedded_dev_credentials() -> Option<DevCredentials> {
    let env_id = option_env!("IRORI_SCREENSCRAPER_DEVID")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let env_pw = option_env!("IRORI_SCREENSCRAPER_DEVPASSWORD")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let (Some(id), Some(pw)) = (env_id, env_pw) {
        return DevCredentials::new(id, pw);
    }
    let id = decode(EMBEDDED_DEVID)?;
    let pw = decode(EMBEDDED_DEVPASSWORD)?;
    DevCredentials::new(&id, &pw)
}

/// Whether this build includes developer credentials without a runtime override.
pub fn has_embedded_credentials() -> bool {
    embedded_dev_credentials().is_some()
}

/// Install or clear an optional runtime override for developer credentials.
pub fn set_runtime_dev_credentials(creds: Option<DevCredentials>) {
    if let Ok(mut slot) = RUNTIME_DEV.write() {
        *slot = creds;
    }
}

/// Return the active runtime override's developer ID, if one is installed.
pub fn runtime_dev_id() -> Option<String> {
    RUNTIME_DEV
        .read()
        .ok()
        .and_then(|slot| slot.as_ref().map(|c| c.dev_id.clone()))
}

/// Return `(devid, devpassword)` from runtime override, compile-time env, or embedded key.
pub fn dev_credentials() -> Option<(String, String)> {
    if let Ok(slot) = RUNTIME_DEV.read()
        && let Some(creds) = slot.as_ref()
    {
        return Some((creds.dev_id.clone(), creds.dev_password.clone()));
    }
    let embedded = embedded_dev_credentials()?;
    Some((embedded.dev_id, embedded.dev_password))
}

/// Whether ScreenScraper developer credentials are currently available.
pub fn is_configured() -> bool {
    dev_credentials().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn embedded_credentials_decode_and_runtime_override_takes_precedence() {
        let _guard = TEST_LOCK.lock().unwrap();
        set_runtime_dev_credentials(None);

        assert!(has_embedded_credentials());
        assert!(is_configured());
        let embedded = embedded_dev_credentials().expect("built-in credentials");
        assert!(!embedded.dev_id.is_empty());
        assert!(!embedded.dev_password.is_empty());
        assert_eq!(runtime_dev_id(), None);

        let custom = DevCredentials::new("custom-id", "custom-secret").unwrap();
        let dbg = format!("{custom:?}");
        assert!(dbg.contains("custom-id"));
        assert!(!dbg.contains("custom-secret"));
        assert!(dbg.contains("[REDACTED]"));

        set_runtime_dev_credentials(Some(custom));
        assert_eq!(runtime_dev_id().as_deref(), Some("custom-id"));
        assert_eq!(
            dev_credentials(),
            Some(("custom-id".to_string(), "custom-secret".to_string()))
        );

        set_runtime_dev_credentials(None);
        assert_eq!(runtime_dev_id(), None);
        assert_eq!(
            dev_credentials(),
            Some((embedded.dev_id, embedded.dev_password))
        );
    }

    #[test]
    fn compile_time_env_overrides_embedded_when_present() {
        let _guard = TEST_LOCK.lock().unwrap();
        set_runtime_dev_credentials(None);
        if let (Some(id), Some(pw)) = (
            option_env!("IRORI_SCREENSCRAPER_DEVID").filter(|s| !s.trim().is_empty()),
            option_env!("IRORI_SCREENSCRAPER_DEVPASSWORD").filter(|s| !s.trim().is_empty()),
        ) {
            assert_eq!(
                dev_credentials(),
                Some((id.trim().to_string(), pw.trim().to_string()))
            );
        } else {
            assert!(has_embedded_credentials());
        }
    }
}
