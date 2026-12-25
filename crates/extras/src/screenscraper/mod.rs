//! Optional ScreenScraper API v2 client for downloading game videos, artwork,
//! and metadata. Never persists credential-bearing URLs or logs passwords.

pub mod client;
pub mod credentials;
pub mod hash;
pub mod systems;
pub mod types;

pub use client::Client;
pub use credentials::{
    SOFTNAME, has_embedded_credentials, is_configured, runtime_dev_id, set_runtime_dev_credentials,
};
pub use hash::{MAX_HASH_BYTES, RomHashes, hash_rom};
pub use systems::system_id;
pub use types::{
    DevCredentials, GameMedia, GameQuery, GameRecord, ScrapeError, UserCredentials, UserInfo,
};

/// Public registration page for free ScreenScraper user accounts.
pub const SIGNUP_URL: &str = "https://www.screenscraper.fr/membreinscription.php";
/// Public ScreenScraper forum where app developers request API credentials.
pub const DEV_FORUM_URL: &str = "https://www.screenscraper.fr/";
