//! Game Jolt site-api JSON models and lenient serde deserializers.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Operating system for picking a Game Jolt build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    Windows,
    Linux,
    Mac,
}

impl Os {
    /// Wire value expected by `/web/client/sync`.
    pub fn client_sync_os(self) -> &'static str {
        match self {
            Os::Windows => "windows",
            Os::Linux => "linux",
            Os::Mac => "mac",
        }
    }
}

/// Collection kinds under `/web/library/games/{kind}/{id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CollectionKind {
    Owned,
    Followed,
    Developer,
    Playlist,
}

impl CollectionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CollectionKind::Owned => "owned",
            CollectionKind::Followed => "followed",
            CollectionKind::Developer => "developer",
            CollectionKind::Playlist => "playlist",
        }
    }

    /// User-scoped collection endpoints prefix the id with `@`.
    pub fn is_user_collection(self) -> bool {
        !matches!(self, CollectionKind::Playlist)
    }
}

/// Deserialize a vec, dropping null or malformed items instead of failing the
/// whole response.
pub(crate) fn lenient_vec<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let values = Option::<Vec<Value>>::deserialize(de)?.unwrap_or_default();
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

fn lenient_u64<'de, D>(de: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(lenient_opt_u64(de)?.unwrap_or(0))
}

fn lenient_opt_u64<'de, D>(de: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(de)?;
    Ok(match val {
        Some(Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_i64().and_then(|v| v.try_into().ok())),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    })
}

fn lenient_bool<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(de)?;
    Ok(match val {
        Some(Value::Bool(b)) => b,
        Some(Value::Number(n)) => n.as_i64().is_some_and(|v| v != 0),
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"),
        _ => false,
    })
}

fn lenient_string<'de, D>(de: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(de)?;
    Ok(match val {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}

fn lenient_opt_string<'de, D>(de: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(de)?;
    Ok(match val {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct User {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub username: String,
    #[serde(deserialize_with = "lenient_string")]
    pub display_name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub img_avatar: String,
}

impl User {
    pub fn name(&self) -> &str {
        if !self.display_name.trim().is_empty() {
            &self.display_name
        } else {
            &self.username
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Compatibility {
    #[serde(deserialize_with = "lenient_bool")]
    pub os_windows: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_windows_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_mac: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_mac_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_linux: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_linux_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_other: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_html: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_flash: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_unity: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_applet: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_silverlight: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub type_rom: bool,
}

impl Compatibility {
    pub fn has_windows(&self) -> bool {
        self.os_windows || self.os_windows_64
    }

    pub fn has_linux(&self) -> bool {
        self.os_linux || self.os_linux_64
    }

    pub fn has_mac(&self) -> bool {
        self.os_mac || self.os_mac_64
    }

    pub fn has_desktop(&self) -> bool {
        self.has_windows() || self.has_linux() || self.has_mac()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MediaItem {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    pub item_type: String,
    #[serde(deserialize_with = "lenient_string")]
    pub img_url: String,
    #[serde(deserialize_with = "lenient_string")]
    pub mediaserver_url: String,
}

impl MediaItem {
    pub fn best_url(&self) -> Option<&str> {
        let med = self.mediaserver_url.trim();
        if !med.is_empty() {
            return Some(med);
        }
        let raw = self.img_url.trim();
        if !raw.is_empty() {
            return Some(raw);
        }
        None
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Game {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub slug: String,
    #[serde(deserialize_with = "lenient_string")]
    pub path: String,
    #[serde(deserialize_with = "lenient_string")]
    pub img_thumbnail: String,
    pub thumbnail_media_item: Option<MediaItem>,
    pub header_media_item: Option<MediaItem>,
    pub developer: Option<User>,
    pub compatibility: Option<Compatibility>,
    #[serde(deserialize_with = "lenient_opt_u64")]
    pub published_on: Option<u64>,
    #[serde(deserialize_with = "lenient_opt_u64")]
    pub modified_on: Option<u64>,
    #[serde(deserialize_with = "lenient_u64")]
    pub development_status: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub category: String,
    #[serde(deserialize_with = "lenient_opt_string")]
    pub description_content: Option<String>,
}

impl Game {
    /// Canonical store page URL on gamejolt.com.
    pub fn store_url(&self) -> String {
        let path = self.path.trim();
        if path.starts_with("http://") || path.starts_with("https://") {
            return path.to_string();
        }
        if path.starts_with('/') {
            return format!("https://gamejolt.com{path}");
        }
        if !self.slug.trim().is_empty() {
            format!(
                "https://gamejolt.com/games/{}/{}",
                self.slug.trim(),
                self.id
            )
        } else {
            format!("https://gamejolt.com/games/game/{}", self.id)
        }
    }

    pub fn thumbnail_url(&self) -> Option<&str> {
        let thumb = self.img_thumbnail.trim();
        if !thumb.is_empty() {
            return Some(thumb);
        }
        self.thumbnail_media_item
            .as_ref()
            .and_then(MediaItem::best_url)
    }

    pub fn header_url(&self) -> Option<&str> {
        self.header_media_item
            .as_ref()
            .and_then(MediaItem::best_url)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameCollection {
    #[serde(deserialize_with = "lenient_string")]
    pub id: String,
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    pub collection_type: String,
    #[serde(deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub slug: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub from_subscription: bool,
    pub owner: Option<User>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LibraryCollections {
    #[serde(rename = "ownedCollection")]
    pub owned: Option<GameCollection>,
    #[serde(rename = "followedCollection")]
    pub followed: Option<GameCollection>,
    #[serde(rename = "developerCollection")]
    pub developer: Option<GameCollection>,
    #[serde(deserialize_with = "lenient_vec")]
    pub collections: Vec<GameCollection>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GamePackage {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub sort: u64,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_game_owner: bool,
    #[serde(deserialize_with = "lenient_string")]
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SellableResource {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Sellable {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    pub sellable_type: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_owned: bool,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_package_id: u64,
    pub resource_model: Option<SellableResource>,
}

impl Sellable {
    pub fn package_id(&self) -> u64 {
        if let Some(res) = &self.resource_model
            && res.id > 0
        {
            return res.id;
        }
        self.game_package_id
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameRelease {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_package_id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub version_number: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub published_on: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BuildFile {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub filename: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub filesize: u64,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_archive: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameBuild {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_package_id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_release_id: u64,
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    pub build_type: String,
    #[serde(deserialize_with = "lenient_string")]
    pub status: String,
    pub primary_file: Option<BuildFile>,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_windows: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_windows_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_mac: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_mac_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_linux: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_linux_64: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub os_other: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub is_installer: bool,
    #[serde(deserialize_with = "lenient_u64")]
    pub modified_on: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub updated_on: u64,
}

impl GameBuild {
    pub fn is_active_downloadable(&self) -> bool {
        self.build_type.eq_ignore_ascii_case("downloadable")
            && (self.status.is_empty() || self.status.eq_ignore_ascii_case("active"))
    }

    pub fn supports(&self, os: Os) -> bool {
        match os {
            Os::Windows => self.os_windows || self.os_windows_64,
            Os::Linux => self.os_linux || self.os_linux_64,
            Os::Mac => self.os_mac || self.os_mac_64,
        }
    }

    pub fn supports_64(&self, os: Os) -> bool {
        match os {
            Os::Windows => self.os_windows_64,
            Os::Linux => self.os_linux_64,
            Os::Mac => self.os_mac_64,
        }
    }

    pub fn filename(&self) -> &str {
        self.primary_file
            .as_ref()
            .map(|f| f.filename.as_str())
            .unwrap_or("")
    }

    pub fn filesize(&self) -> u64 {
        self.primary_file.as_ref().map(|f| f.filesize).unwrap_or(0)
    }

    pub fn effective_modified_on(&self) -> u64 {
        self.modified_on.max(self.updated_on)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LaunchOption {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_build_id: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub os: String,
    #[serde(deserialize_with = "lenient_string")]
    pub executable_path: String,
}

impl LaunchOption {
    pub fn matches_os(&self, os: Os) -> bool {
        let lower = self.os.to_ascii_lowercase();
        match os {
            Os::Windows => lower == "windows" || lower == "windows_64",
            Os::Linux => lower == "linux" || lower == "linux_64",
            Os::Mac => lower == "mac" || lower == "mac_64",
        }
    }

    pub fn is_64(&self) -> bool {
        self.os.to_ascii_lowercase().ends_with("_64")
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct GameOverview {
    #[serde(deserialize_with = "lenient_vec")]
    pub packages: Vec<GamePackage>,
    #[serde(deserialize_with = "lenient_vec")]
    pub releases: Vec<GameRelease>,
    #[serde(deserialize_with = "lenient_vec")]
    pub builds: Vec<GameBuild>,
    #[serde(rename = "launchOptions", deserialize_with = "lenient_vec")]
    pub launch_options: Vec<LaunchOption>,
    #[serde(deserialize_with = "lenient_vec")]
    pub sellables: Vec<Sellable>,
    #[serde(rename = "mediaItems", deserialize_with = "lenient_vec")]
    pub media_items: Vec<MediaItem>,
    #[serde(rename = "metaDescription", deserialize_with = "lenient_opt_string")]
    pub meta_description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct GameHeader {
    pub game: Option<Game>,
    #[serde(rename = "trophiesCount", deserialize_with = "lenient_u64")]
    pub trophies_count: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ClientSyncRequest {
    pub games: HashMap<String, u64>,
    pub builds: HashMap<String, u64>,
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateBuild {
    #[serde(rename = "packageId", deserialize_with = "lenient_u64")]
    pub package_id: u64,
    #[serde(rename = "newBuildId", deserialize_with = "lenient_u64")]
    pub new_build_id: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ClientSyncResponse {
    #[serde(rename = "updateBuilds", deserialize_with = "lenient_vec")]
    pub update_builds: Vec<UpdateBuild>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameTrophy {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub difficulty: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(deserialize_with = "lenient_u64")]
    pub experience: u64,
    #[serde(deserialize_with = "lenient_string")]
    pub img_thumbnail: String,
    #[serde(deserialize_with = "lenient_bool")]
    pub has_thumbnail: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub secret: bool,
    #[serde(deserialize_with = "lenient_bool")]
    pub visible: bool,
    #[serde(deserialize_with = "lenient_u64")]
    pub sort: u64,
}

impl GameTrophy {
    pub fn difficulty_label(&self) -> &'static str {
        match self.difficulty {
            1 => "Bronze",
            2 => "Silver",
            3 => "Gold",
            4 => "Platinum",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserGameTrophy {
    #[serde(deserialize_with = "lenient_u64")]
    pub id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_id: u64,
    #[serde(deserialize_with = "lenient_u64")]
    pub game_trophy_id: u64,
    /// Unlock timestamp as milliseconds (or seconds) since Unix epoch.
    #[serde(deserialize_with = "lenient_opt_u64")]
    pub logged_on: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrophiesResponse {
    #[serde(deserialize_with = "lenient_vec")]
    pub trophies: Vec<GameTrophy>,
    #[serde(rename = "trophiesAchieved", deserialize_with = "lenient_vec")]
    pub achieved: Vec<UserGameTrophy>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameToken {
    #[serde(deserialize_with = "lenient_string")]
    pub username: String,
    #[serde(deserialize_with = "lenient_string")]
    pub token: String,
}
