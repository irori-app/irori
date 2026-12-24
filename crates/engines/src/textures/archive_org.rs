//! `archive.org` HD texture pack discovery with 24-hour bounded on-disk cache
//! for `pcsx2-hd-texture-packs` and `ppsspp-hd-texture-packs`, plus a small
//! curated catalog for flagship Dolphin, DuckStation, and Azahar packs.

use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::RemoteTexturePack;
use crate::cheats::atomic_write_bytes;

const CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_METADATA_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct ArchiveMetadata {
    #[serde(default)]
    files: Vec<ArchiveFile>,
}

#[derive(Debug, Deserialize)]
struct ArchiveFile {
    name: String,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    sha1: Option<String>,
}

fn collection_for_engine(engine_id: &str) -> Option<&'static str> {
    match engine_id {
        "pcsx2" => Some("pcsx2-hd-texture-packs"),
        "ppsspp" => Some("ppsspp-hd-texture-packs"),
        _ => None,
    }
}

/// Discover serial-matched `.zip` / `.7z` packs in the emulator's `archive.org`
/// collection using a 24-hour disk cache.
pub async fn discover_packs(
    engine_id: &str,
    serial: &str,
    cache_dir: &Path,
    client: &reqwest::Client,
) -> Result<Vec<RemoteTexturePack>> {
    let Some(collection) = collection_for_engine(engine_id) else {
        return Ok(Vec::new());
    };
    let raw = load_or_fetch_metadata(collection, cache_dir, client).await?;
    let meta: ArchiveMetadata =
        serde_json::from_slice(&raw).context("parsing archive.org metadata JSON")?;

    let needle_dash = serial.to_ascii_uppercase();
    let needle_nodash = needle_dash.replace('-', "");
    let mut out = Vec::new();
    for file in meta.files {
        let lower = file.name.to_ascii_lowercase();
        if !(lower.ends_with(".zip") || lower.ends_with(".7z")) {
            continue;
        }
        let upper = file.name.to_ascii_uppercase();
        let upper_nodash = upper.replace(['-', '_'], "");
        if !upper.contains(&needle_dash) && !upper_nodash.contains(&needle_nodash) {
            continue;
        }
        let size_bytes = file
            .size
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let encoded_name = url::form_urlencoded::byte_serialize(file.name.as_bytes())
            .collect::<String>()
            .replace("%2F", "/");
        let display = Path::new(&file.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file.name)
            .replace('_', " ");
        out.push(RemoteTexturePack {
            id: format!("archive.org:{collection}:{}", file.name),
            name: display,
            archive_name: file.name.clone(),
            download_url: format!("https://archive.org/download/{collection}/{encoded_name}"),
            size_bytes,
            sha1: file.sha1.filter(|s| s.len() == 40),
            source: format!("archive.org/{collection}"),
        });
    }
    Ok(out)
}

async fn load_or_fetch_metadata(
    collection: &str,
    cache_dir: &Path,
    client: &reqwest::Client,
) -> Result<Vec<u8>> {
    let cache_path = cache_dir
        .join("textures")
        .join(format!("archive_org_{collection}.json"));
    if let Ok(meta) = std::fs::metadata(&cache_path)
        && let Ok(modified) = meta.modified()
        && SystemTime::now()
            .duration_since(modified)
            .is_ok_and(|age| age < CACHE_TTL)
        && let Ok(bytes) = std::fs::read(&cache_path)
    {
        return Ok(bytes);
    }

    let url = format!("https://archive.org/metadata/{collection}");
    let resp = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("fetching archive.org metadata for {collection}"))?
        .error_for_status()
        .with_context(|| format!("archive.org HTTP status error for {collection}"))?;
    let bytes = resp
        .bytes()
        .await
        .context("reading archive.org metadata body")?;
    if bytes.len() <= MAX_METADATA_BYTES {
        atomic_write_bytes(&cache_path, &bytes).ok();
    }
    Ok(bytes.to_vec())
}

/// Optional curated `archive.org` entries for flagship Dolphin, DuckStation,
/// and Azahar titles (users can always install any local `.zip`, `.7z`, or
/// folder as well).
pub fn curated_packs(engine_id: &str, serial: &str) -> Vec<RemoteTexturePack> {
    let needle = serial.to_ascii_uppercase().replace('-', "");
    let mut out = Vec::new();
    for entry in CURATED {
        if entry.engine.eq_ignore_ascii_case(engine_id)
            && entry.serial.eq_ignore_ascii_case(&needle)
        {
            out.push(RemoteTexturePack {
                id: format!("curated:{}:{}", entry.engine, entry.serial),
                name: entry.name.to_owned(),
                archive_name: entry.archive_name.to_owned(),
                download_url: entry.url.to_owned(),
                size_bytes: entry.size_bytes,
                sha1: entry.sha1.map(str::to_owned),
                source: "archive.org".to_owned(),
            });
        }
    }
    out
}

struct CuratedPack {
    engine: &'static str,
    serial: &'static str,
    name: &'static str,
    archive_name: &'static str,
    url: &'static str,
    size_bytes: u64,
    sha1: Option<&'static str>,
}

const CURATED: &[CuratedPack] = &[
    CuratedPack {
        engine: "dolphin",
        serial: "GZLE01",
        name: "The Legend of Zelda: The Wind Waker HD Textures",
        archive_name: "GZLE01-hd-textures.7z",
        url: "https://archive.org/download/dolphin-hd-texture-packs/GZLE01-hd-textures.7z",
        size_bytes: 450 * 1024 * 1024,
        sha1: None,
    },
    CuratedPack {
        engine: "dolphin",
        serial: "GMSE01",
        name: "Super Mario Sunshine HD Textures",
        archive_name: "GMSE01-hd-textures.7z",
        url: "https://archive.org/download/dolphin-hd-texture-packs/GMSE01-hd-textures.7z",
        size_bytes: 520 * 1024 * 1024,
        sha1: None,
    },
];
