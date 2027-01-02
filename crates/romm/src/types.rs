//! Resilient serde models for RomM OpenAPI responses.
//!
//! Every struct tolerates missing fields and explicit JSON `null` values on
//! collection/scalar fields so Irori remains compatible across RomM server
//! releases.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn lenient_opt_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    let parsed = match val {
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Some(serde_json::Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    };
    Ok(parsed.filter(|&id| id > 0))
}

fn lenient_opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<String>::deserialize(deserializer)?;
    Ok(val.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

/// Percent-encode a single URL path segment (RFC 3986 unreserved characters are
/// kept literal so filenames with spaces, `#`, `?`, `%`, or brackets never
/// break path resolution).
pub(crate) fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(*byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Authenticated RomM user returned by `GET /api/users/me`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub username: String,
    pub email: Option<String>,
    pub role: Option<String>,
}

/// Gaming platform returned by `GET /api/platforms`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Platform {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub slug: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_slug: String,
    #[serde(deserialize_with = "null_as_default")]
    pub name: String,
    pub custom_name: Option<String>,
    pub display_name: Option<String>,
    pub igdb_slug: Option<String>,
    pub libretro_slug: Option<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub rom_count: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_size_bytes: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub missing_from_fs: bool,
}

impl Platform {
    /// Best human-readable label for this platform, preferring user-configured
    /// custom/display names over raw slugs.
    pub fn label(&self) -> &str {
        let candidates = [
            self.custom_name.as_deref(),
            self.display_name.as_deref(),
            Some(self.name.as_str()),
            Some(self.slug.as_str()),
            Some(self.fs_slug.as_str()),
        ];
        candidates
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("")
    }
}

/// Provider metadata attached to a [`Rom`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RomMetadata {
    #[serde(deserialize_with = "null_as_default")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub companies: Vec<String>,
    pub first_release_date: Option<i64>,
}

/// Individual file inside a multi-file [`Rom`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RomFile {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub rom_id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub file_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub file_path: String,
    #[serde(deserialize_with = "null_as_default")]
    pub file_size_bytes: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub full_path: String,
    /// What the file is (`game`, `update`, `dlc`, `soundtrack`...), or empty
    /// when RomM has not classified it.
    #[serde(deserialize_with = "null_as_default")]
    pub category: String,
}

impl RomFile {
    /// Relative RomM API path for downloading this individual file.
    pub fn content_api_path(&self) -> String {
        format!(
            "/api/roms/{}/files/content/{}",
            self.id,
            encode_path_segment(&self.file_name)
        )
    }
}

/// ROM entry returned by `GET /api/roms` and `GET /api/roms/{id}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rom {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub platform_id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub platform_slug: String,
    pub platform_display_name: Option<String>,
    pub name: Option<String>,
    /// Folder holding this ROM, from the RomM library root (`roms/wii`).
    #[serde(deserialize_with = "null_as_default")]
    pub fs_path: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_name_no_ext: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_name_no_tags: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_extension: String,
    #[serde(deserialize_with = "null_as_default")]
    pub fs_size_bytes: u64,
    pub summary: Option<String>,
    pub path_cover_large: Option<String>,
    pub path_cover_small: Option<String>,
    pub url_cover: Option<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub multi: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub has_multiple_files: bool,
    /// A game owned on a disc or cartridge: RomM holds no file for it.
    #[serde(deserialize_with = "null_as_default")]
    pub is_physical: bool,
    /// Details only, such as a game of a linked Steam account: RomM holds no
    /// file for it.
    #[serde(deserialize_with = "null_as_default")]
    pub is_metadata_only: bool,
    #[serde(default, deserialize_with = "lenient_opt_u64")]
    pub ra_id: Option<u64>,
    #[serde(default, deserialize_with = "lenient_opt_string")]
    pub md5_hash: Option<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub files: Vec<RomFile>,
    #[serde(deserialize_with = "null_as_default")]
    pub metadatum: RomMetadata,
}

impl Rom {
    /// Best human-readable title for this ROM, falling back through RomM's
    /// cleaned filename variants.
    pub fn display_name(&self) -> &str {
        let candidates = [
            self.name.as_deref(),
            Some(self.fs_name_no_tags.as_str()),
            Some(self.fs_name_no_ext.as_str()),
            Some(self.fs_name.as_str()),
        ];
        candidates
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("")
    }

    /// Whether this ROM spans multiple files (multi-disc, cue/bin, etc.).
    pub fn is_multi_file(&self) -> bool {
        self.multi || self.has_multiple_files || self.files.len() > 1
    }

    /// Highest-resolution cover path or URL advertised by RomM.
    pub fn best_cover(&self) -> Option<&str> {
        let candidates = [
            self.path_cover_large.as_deref(),
            self.path_cover_small.as_deref(),
            self.url_cover.as_deref(),
        ];
        candidates
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|s| !s.is_empty())
    }

    /// Relative RomM API path for downloading this ROM's primary content.
    pub fn content_api_path(&self) -> String {
        format!(
            "/api/roms/{}/content/{}",
            self.id,
            encode_path_segment(&self.fs_name)
        )
    }
}

/// Paginated response envelope supporting both RomM's standard
/// `{ items, total, limit, offset }` object and legacy bare JSON arrays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageResponse<T> {
    pub items: Vec<T>,
    pub total: Option<usize>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    /// True when the server returned a bare JSON array instead of a paginated
    /// object envelope.
    pub is_bare_array: bool,
}

impl<T> Default for PageResponse<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            total: None,
            limit: None,
            offset: None,
            is_bare_array: false,
        }
    }
}

impl<'de, T> Deserialize<'de> for PageResponse<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct PageVisitor<T>(PhantomData<T>);

        impl<'de, T> Visitor<'de> for PageVisitor<T>
        where
            T: Deserialize<'de>,
        {
            type Value = PageResponse<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a paginated RomM response object or a JSON array")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                let total = Some(items.len());
                Ok(PageResponse {
                    items,
                    total,
                    limit: None,
                    offset: None,
                    is_bare_array: true,
                })
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut items: Vec<T> = Vec::new();
                let mut total: Option<usize> = None;
                let mut limit: Option<usize> = None;
                let mut offset: Option<usize> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "items" => {
                            items = map.next_value::<Option<Vec<T>>>()?.unwrap_or_default();
                        }
                        "total" => {
                            total = map.next_value()?;
                        }
                        "limit" => {
                            limit = map.next_value()?;
                        }
                        "offset" => {
                            offset = map.next_value()?;
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                Ok(PageResponse {
                    items,
                    total,
                    limit,
                    offset,
                    is_bare_array: false,
                })
            }
        }

        deserializer.deserialize_any(PageVisitor(PhantomData))
    }
}
