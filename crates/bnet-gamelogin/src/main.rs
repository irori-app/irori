// SPDX-License-Identifier: GPL-3.0-or-later
//! `irori-bnet-gamelogin`: Windows helper that hands a Battle.net auto-login
//! token to a Blizzard game and launches it.
//!
//! On Linux/macOS this binary is compiled for Windows (`irori-bnet-gamelogin.exe`)
//! and executed inside the game's Wine/Proton prefix because `WEB_TOKEN` must be
//! encrypted with Win32 DPAPI (`CryptProtectData`) under the prefix's Windows
//! user key. On native Windows it runs directly.
//!
//! Usage: `irori-bnet-gamelogin <request-json-path>`
//!
//! The request file (owner-only `0600`, max 64 KiB) is read and deleted
//! immediately before parsing or launching. Values are written under
//! `HKCU\Software\Blizzard Entertainment\Battle.net\Launch Options\<key>`,
//! secrets are DPAPI-encrypted as `REG_BINARY`, the game runs inside a Windows
//! Job Object, secrets are deleted once the game process tree exits, and the
//! game's exit status is returned.

// Without a console: Wine would open an extra console window for the helper.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
use std::collections::BTreeMap;
#[cfg(any(windows, test))]
use std::fs::{self, File};
#[cfg(any(windows, test))]
use std::io::Read as _;
#[cfg(any(windows, test))]
use std::path::Path;
use std::process::ExitCode;

#[cfg(any(windows, test))]
use serde::Deserialize;

#[cfg(windows)]
mod windows;

/// Maximum accepted request JSON size (64 KiB).
#[cfg(any(windows, test))]
pub(crate) const MAX_REQUEST_BYTES: u64 = 64 * 1024;

/// Launch request loaded from the one-shot JSON file passed in `argv[1]`.
///
/// Intentionally does not implement `Debug` so secret tokens can never leak
/// into logs or error formatting.
#[cfg(any(windows, test))]
#[derive(Deserialize)]
pub(crate) struct Request {
    pub(crate) key: String,
    #[serde(default)]
    pub(crate) values: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) secrets: BTreeMap<String, String>,
    /// Shared values under sibling Launch Options keys (such as `BNA`), kept
    /// across launches.
    #[serde(default)]
    pub(crate) shared: BTreeMap<String, BTreeMap<String, String>>,
    pub(crate) exe: String,
    #[serde(default)]
    pub(crate) args: Vec<String>,
}

/// Reads up to [`MAX_REQUEST_BYTES`] from `path` and deletes the file
/// immediately before returning, whether reading succeeded or failed.
#[cfg(any(windows, test))]
pub(crate) fn take_request_file(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    let read = File::open(path)
        .and_then(|file| file.take(MAX_REQUEST_BYTES + 1).read_to_string(&mut text));
    // The file carries the one-time token: delete it before doing anything else.
    let removed = fs::remove_file(path);
    match (read, removed) {
        (Err(error), _) => Err(format!("could not read request file: {error}")),
        (Ok(_), Err(error)) => Err(format!("could not remove request file: {error}")),
        (Ok(bytes), Ok(())) if (bytes as u64) > MAX_REQUEST_BYTES => {
            Err(format!("request file exceeds {MAX_REQUEST_BYTES} bytes"))
        }
        (Ok(_), Ok(())) => Ok(text),
    }
}

/// Parses and validates the JSON request without ever quoting secret content in
/// error messages.
#[cfg(any(windows, test))]
pub(crate) fn parse_request(json_text: &str) -> Result<Request, String> {
    // serde_json's Display output can quote fragments of the input; report only
    // the location so secret tokens can never appear in stderr.
    let request: Request = serde_json::from_str(json_text).map_err(|error| {
        format!(
            "bad request JSON at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    validate_request(&request)?;
    Ok(request)
}

#[cfg(any(windows, test))]
fn is_valid_subkey(key: &str) -> bool {
    !key.is_empty() && !key.contains('\\') && !key.contains('\0')
}

#[cfg(any(windows, test))]
fn validate_request(request: &Request) -> Result<(), String> {
    if !is_valid_subkey(&request.key) {
        return Err("bad request: invalid registry key".to_string());
    }
    if !request.shared.keys().all(|k| is_valid_subkey(k)) {
        return Err("bad request: invalid shared registry key".to_string());
    }
    if request.exe.is_empty() || request.exe.contains('\0') {
        return Err("bad request: invalid executable path".to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn main() -> ExitCode {
    windows::main()
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("irori-bnet-gamelogin: this helper only runs on Windows (or inside Wine/Proton)");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_request_with_shared_values_and_secrets() {
        let json = r#"{
            "key": "WTCG",
            "values": {
                "REGION": "US",
                "LOCALE": "enUS"
            },
            "secrets": {
                "WEB_TOKEN": "US-0123456789abcdef0123456789abcdef-123456"
            },
            "shared": {
                "BNA": {
                    "CONNECTION_STRING_US": "us.actual.battle.net",
                    "CONNECTION_STRING_EU": "eu.actual.battle.net",
                    "CONNECTION_STRING_KR": "kr.actual.battle.net"
                }
            },
            "exe": "Z:\\games\\Hearthstone\\Hearthstone.exe",
            "args": ["-uid", "hs_beta"]
        }"#;
        let req = parse_request(json).expect("valid request");
        assert_eq!(req.key, "WTCG");
        assert_eq!(req.values.get("REGION").map(String::as_str), Some("US"));
        assert_eq!(
            req.secrets.get("WEB_TOKEN").map(String::as_str),
            Some("US-0123456789abcdef0123456789abcdef-123456")
        );
        assert_eq!(
            req.shared
                .get("BNA")
                .and_then(|bna| bna.get("CONNECTION_STRING_US"))
                .map(String::as_str),
            Some("us.actual.battle.net")
        );
        assert_eq!(req.exe, r"Z:\games\Hearthstone\Hearthstone.exe");
        assert_eq!(req.args, vec!["-uid", "hs_beta"]);
    }

    #[test]
    fn parses_minimal_request_with_defaults() {
        let json = r#"{"key":"WoW","exe":"C:\\Games\\WoW\\Wow.exe"}"#;
        let req = parse_request(json).expect("minimal request");
        assert_eq!(req.key, "WoW");
        assert!(req.values.is_empty());
        assert!(req.secrets.is_empty());
        assert!(req.shared.is_empty());
        assert!(req.args.is_empty());
    }

    #[test]
    fn rejects_invalid_keys_and_exe() {
        for bad in [
            r#"{"key":"","exe":"game.exe"}"#,
            r#"{"key":"WTCG\\Evil","exe":"game.exe"}"#,
            r#"{"key":"WTCG\u0000","exe":"game.exe"}"#,
            r#"{"key":"WTCG","shared":{"":{"A":"B"}},"exe":"game.exe"}"#,
            r#"{"key":"WTCG","shared":{"BNA\\Sub":{"A":"B"}},"exe":"game.exe"}"#,
            r#"{"key":"WTCG","exe":""}"#,
            r#"{"key":"WTCG","exe":"game\u0000.exe"}"#,
        ] {
            assert!(parse_request(bad).is_err(), "expected error for: {bad}");
        }
    }

    #[test]
    fn malformed_json_error_never_quotes_secret_token() {
        let secret = "US-SUPER-SECRET-TOKEN-998877665544332211";
        let malformed =
            format!(r#"{{"key":"WTCG","secrets":{{"WEB_TOKEN":"{secret}"}},"exe":INVALID}}"#);
        let err = parse_request(&malformed)
            .err()
            .expect("malformed JSON must fail");
        assert!(!err.contains(secret), "error leaked secret: {err}");
        assert!(err.contains("line 1"), "expected line number in: {err}");
    }

    #[test]
    fn take_request_file_reads_and_deletes_immediately() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let path = dir.join(format!("irori-bnet-gamelogin-test-{pid}.json"));
        let body = r#"{"key":"WTCG","exe":"Hearthstone.exe"}"#;
        fs::write(&path, body).expect("write temp request");
        assert!(path.exists());

        let text = take_request_file(&path).expect("take request");
        assert_eq!(text, body);
        assert!(!path.exists(), "request file must be deleted on read");
    }

    #[test]
    fn take_request_file_rejects_oversized_and_still_deletes() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let path = dir.join(format!("irori-bnet-gamelogin-oversized-{pid}.json"));
        let oversized = "a".repeat((MAX_REQUEST_BYTES as usize) + 16);
        fs::write(&path, oversized).expect("write oversized request");
        assert!(path.exists());

        let err = take_request_file(&path).expect_err("oversized request must fail");
        assert!(err.contains("exceeds"));
        assert!(
            !path.exists(),
            "oversized request file must still be deleted"
        );
    }
}
