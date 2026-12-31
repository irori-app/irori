//! Request/response types for ScreenScraper API v2.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Optional runtime ScreenScraper API developer credentials (`devid` / `devpassword`),
/// stored via `irori-secrets` when overriding the built-in application key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevCredentials {
    pub dev_id: String,
    pub dev_password: String,
}

impl std::fmt::Debug for DevCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevCredentials")
            .field("dev_id", &self.dev_id)
            .field("dev_password", &"[REDACTED]")
            .finish()
    }
}

impl DevCredentials {
    pub fn new(dev_id: &str, dev_password: &str) -> Option<Self> {
        let id = dev_id.trim();
        let pw = dev_password.trim();
        (!id.is_empty() && !pw.is_empty()).then(|| Self {
            dev_id: id.to_string(),
            dev_password: pw.to_string(),
        })
    }
}

/// End-user ScreenScraper account credentials (stored via `irori-secrets`).
#[derive(Clone, Serialize, Deserialize)]
pub struct UserCredentials {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for UserCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserCredentials")
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

impl UserCredentials {
    pub fn new(username: &str, password: &str) -> Option<Self> {
        let u = username.trim();
        let p = password.trim();
        (!u.is_empty() && !p.is_empty()).then(|| Self {
            username: u.to_string(),
            password: p.to_string(),
        })
    }
}

/// Account info returned by `ssuserInfos.php`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    pub username: String,
    pub max_threads: u32,
    pub requests_today: u32,
    pub max_requests_per_day: u32,
}

impl UserInfo {
    pub fn remaining(&self) -> u32 {
        self.max_requests_per_day
            .saturating_sub(self.requests_today)
    }
}

/// Query identifying a game or ROM for `jeuInfos.php`.
#[derive(Debug, Clone, Default)]
pub struct GameQuery {
    pub system_id: Option<u32>,
    pub rom_name: String,
    pub rom_size: Option<u64>,
    pub crc: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
}

/// Downloadable media URLs returned by `jeuInfos.php`.
/// Never persist these URLs to disk because they contain credentials.
#[derive(Default)]
pub struct GameMedia {
    pub video: Option<String>,
    pub video_normalized: Option<String>,
    pub box_2d: Option<String>,
    pub wheel: Option<String>,
    pub fanart: Option<String>,
    pub screenshot: Option<String>,
    pub manual: Option<String>,
}

/// Parsed game record from `jeuInfos.php`.
#[derive(Default)]
pub struct GameRecord {
    pub id: Option<u64>,
    pub system: Option<u32>,
    pub verified: bool,
    pub name: Option<String>,
    pub synopsis: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub release_date: Option<String>,
    pub media: GameMedia,
}

#[derive(Debug, Error)]
pub enum ScrapeError {
    #[error("ScreenScraper is not enabled in this build")]
    NotConfigured,
    #[error("Invalid ScreenScraper API ID or password")]
    InvalidDevCredentials,
    #[error("Invalid ScreenScraper username or password")]
    Unauthorized,
    #[error("ScreenScraper daily request limit reached")]
    QuotaExceeded,
    #[error("Game not found on ScreenScraper")]
    NotFound,
    #[error("ScreenScraper request failed: {0}")]
    Http(String),
}
