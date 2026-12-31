//! Disk-cached `unbaked.games` catalog index (`ETag` / `If-Modified-Since`)
//! and lazy per-game project resolution.

use std::io::BufReader;

use anyhow::{Context as _, Result, bail};
use irori_core_io::{json_store, net};
use irori_recomp_api::{
    CatalogEntry, DEFAULT_CATALOG_URL, DEFAULT_UNBAKED_API_URL, UnbakedFetchStatus,
};

use super::{HttpValidators, file_age_secs, touch_mtime};
use crate::records::Layout;

/// Freshness TTL for the on-disk `unbaked.games` catalog index and per-game cache (6 hours).
pub(crate) const UNBAKED_FRESH_SECS: u64 = 6 * 3600;

/// Effective `unbaked.games` API base URL: enabled by default when using the
/// default RecompLauncher catalog URL, disabled when a custom catalog URL is
/// set (unless overridden explicitly in `layout.unbaked_api_url` for tests).
pub(crate) fn unbaked_api_url(layout: &Layout, configured_rl_url: &str) -> Option<String> {
    if let Some(over) = &layout.unbaked_api_url {
        let trimmed = over.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if layout.catalog_url.is_some() {
        return None;
    }
    let trimmed = configured_rl_url.trim();
    let is_default = trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_CATALOG_URL);
    is_default.then(|| DEFAULT_UNBAKED_API_URL.to_owned())
}

pub(super) fn load_cached_unbaked(layout: &Layout) -> Option<Vec<CatalogEntry>> {
    let file = std::fs::File::open(layout.unbaked_catalog_file()).ok()?;
    match serde_json::from_reader::<_, Vec<CatalogEntry>>(BufReader::new(file)) {
        Ok(list) if !list.is_empty() => Some(list),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!("ignoring unreadable cached unbaked.games catalog: {e:#}");
            None
        }
    }
}

pub(super) async fn fetch_or_cached_unbaked(
    layout: &Layout,
    base_url: &str,
    force: bool,
) -> Result<Vec<CatalogEntry>> {
    let cached_path = layout.unbaked_catalog_file();
    let cached = load_cached_unbaked(layout);
    if !force
        && file_age_secs(&cached_path).is_some_and(|age| age < UNBAKED_FRESH_SECS)
        && let Some(entries) = cached
    {
        return Ok(entries);
    }
    if net::working_offline() {
        return cached.context("Working offline and no cached unbaked.games catalog is available");
    }

    let validators: HttpValidators = if cached.is_some() {
        json_store::read_or_default(&layout.unbaked_tag_file())
    } else {
        HttpValidators::default()
    };

    let fetch = irori_recomp_api::fetch_unbaked_catalog(
        &irori_core_io::http::client(),
        base_url,
        validators.etag.as_deref(),
        validators.last_modified.as_deref(),
    )
    .await;

    match fetch {
        Ok(UnbakedFetchStatus::NotModified) => {
            if let Err(e) = touch_mtime(&cached_path) {
                tracing::debug!("touching unbaked.games catalog mtime: {e:#}");
            }
            cached.context("unbaked.games returned 304 Not Modified without a local cache")
        }
        Ok(UnbakedFetchStatus::Updated {
            entries,
            etag,
            last_modified,
        }) if !entries.is_empty() => {
            if let Err(e) = json_store::write_compact(&cached_path, &entries) {
                tracing::warn!("saving unbaked.games catalog cache: {e:#}");
            }
            if let Err(e) = json_store::write_compact(
                &layout.unbaked_tag_file(),
                &HttpValidators {
                    etag,
                    last_modified,
                },
            ) {
                tracing::warn!("saving unbaked.games catalog validators: {e:#}");
            }
            Ok(entries)
        }
        Ok(UnbakedFetchStatus::Updated { .. }) => {
            if let Some(entries) = cached {
                Ok(entries)
            } else {
                bail!("unbaked.games catalog returned an empty list")
            }
        }
        Err(e) => {
            if let Some(entries) = cached {
                tracing::warn!("unbaked.games catalog refresh failed; using cached copy: {e:#}");
                Ok(entries)
            } else {
                tracing::warn!("unbaked.games catalog fetch failed: {e:#}");
                Err(e)
            }
        }
    }
}

/// Fetch and cache individual upstream projects for an `unbaked.games` game `slug`.
pub(crate) async fn fetch_unbaked_projects_cached(
    layout: &Layout,
    base_url: &str,
    slug: &str,
) -> Result<Vec<CatalogEntry>> {
    let cache_path = layout.unbaked_game_cache_file(slug);
    let cached: Option<Vec<CatalogEntry>> = json_store::read(&cache_path).ok().flatten();
    if file_age_secs(&cache_path).is_some_and(|age| age < UNBAKED_FRESH_SECS)
        && let Some(projects) = cached
    {
        return Ok(projects);
    }
    if net::working_offline() {
        return cached.context("Working offline and no cached project list is available");
    }

    match irori_recomp_api::fetch_unbaked_game_projects(
        &irori_core_io::http::client(),
        base_url,
        slug,
    )
    .await
    {
        Ok(projects) => {
            if let Err(e) = json_store::write_compact(&cache_path, &projects) {
                tracing::warn!("saving unbaked.games projects cache for {slug}: {e:#}");
            }
            Ok(projects)
        }
        Err(e) => {
            if let Some(projects) = cached {
                tracing::warn!("using cached unbaked.games projects for {slug}: {e:#}");
                Ok(projects)
            } else {
                Err(e)
            }
        }
    }
}
