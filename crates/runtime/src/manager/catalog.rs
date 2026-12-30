//! Release catalog fetching, merging, caching, and update checks for
//! [`super::ReleaseKind`] builds.

use std::path::Path;

use anyhow::{Context as _, Result};

use super::{
    CACHE_SCHEMA_VERSION, GhRelease, Release, ReleaseKind, ReleaseStore, host_arch,
    is_compatible_download, is_regular_version, releases_from_github,
};
use crate::download;
use crate::locations;
use crate::release_checks::{self, CheckKind};

/// Fetch the newest `count` releases of a source from GitHub.
pub async fn fetch_releases(kind: ReleaseKind, count: u32) -> Result<Vec<Release>> {
    anyhow::ensure!(
        ReleaseKind::available().contains(&kind),
        "This runtime source is not available on this operating system"
    );
    fetch_releases_at(kind, &kind.list_url(count), host_arch()).await
}

/// A source's release list, unless its feed or ETag says nothing changed since
/// the list in the cache was fetched (`Ok(None)`). GitHub's API is asked only
/// within the budget [`release_checks`] allows `check`.
async fn check_source(
    kind: ReleaseKind,
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Vec<Release>>> {
    anyhow::ensure!(
        ReleaseKind::available().contains(&kind),
        "This runtime source is not available on this operating system"
    );
    if kind == ReleaseKind::Sikarugir {
        return crate::sikarugir::check_source(has_cached, check).await;
    }
    let ty = kind.type_str();
    let url = kind.list_url(50);
    let body = match release_checks::fetch_guarded_json(&url, ty, has_cached, check)
        .await
        .with_context(|| format!("could not fetch {ty} releases"))?
    {
        release_checks::GuardedFetch::Unchanged => return Ok(None),
        release_checks::GuardedFetch::NotFound => return Ok(Some(Vec::new())),
        release_checks::GuardedFetch::Updated(body) => body,
    };
    let gh: Vec<GhRelease> = irori_core_io::json_store::from_str(&body)
        .with_context(|| format!("could not fetch {ty} releases"))?;
    Ok(Some(releases_from_github(kind, gh, host_arch())))
}

pub(super) async fn fetch_releases_at(
    kind: ReleaseKind,
    url: &str,
    arch: &str,
) -> Result<Vec<Release>> {
    if kind == ReleaseKind::Sikarugir {
        let engine_list =
            (url == crate::sikarugir::RELEASE_URL).then_some(crate::sikarugir::ENGINE_LIST_URL);
        return crate::sikarugir::fetch_releases_at(url, engine_list).await;
    }
    let gh: Vec<GhRelease> = download::get_json(url)
        .await
        .with_context(|| format!("could not fetch {} releases", kind.type_str()))?;
    Ok(releases_from_github(kind, gh, arch))
}

pub(super) fn keep_cached(r: &Release) -> bool {
    is_compatible_download(&r.kind, &r.download, host_arch())
        || r.install_dir
            .as_deref()
            .is_some_and(|d| !d.is_empty() && Path::new(d).is_dir())
}

/// Order releases with synthetic `-latest` entries first, then newest date
/// first. Keeping `-latest` ahead of newer prereleases ensures update checks,
/// default downloads, and UI lists treat the tracked stable channel as primary.
pub(super) fn sort_releases(releases: &mut [Release]) {
    irori_core::util::sort_by(releases, |a, b| {
        b.is_latest()
            .cmp(&a.is_latest())
            .then_with(|| b.date.cmp(&a.date))
    });
}

/// Merge freshly fetched releases of `fetched` sources into the cache,
/// carrying install state over and flagging updates of installed `-latest`
/// builds.
pub(super) fn merge(
    cached: Vec<Release>,
    fresh: Vec<Release>,
    fetched: &[ReleaseKind],
) -> Vec<Release> {
    let fetched_types: Vec<&str> = fetched.iter().map(|k| k.type_str()).collect();
    let mut result: Vec<Release> = Vec::new();
    let mut fresh = fresh;
    for old in cached.into_iter().filter(keep_cached) {
        if !fetched_types.contains(&old.kind.as_str()) {
            result.push(old);
            continue;
        }
        let on_disk = old
            .install_dir
            .as_deref()
            .is_some_and(|d| !d.is_empty() && Path::new(d).is_dir());
        if !on_disk {
            continue;
        }
        match fresh.iter_mut().find(|n| old.same_as(n)) {
            Some(new) => {
                new.install_dir = old.install_dir.clone();
                new.previous_dir = old.previous_dir.clone();
                new.is_installed = old.is_installed;
                new.disksize = old.disksize;
                let changed = new.download != old.download || new.checksum != old.checksum;
                new.has_update = Some(changed || old.has_update == Some(true));
            }
            None => result.push(old),
        }
    }
    result.extend(fresh);
    sort_releases(&mut result);
    result
}

pub(super) fn read_store() -> ReleaseStore {
    irori_core_io::json_store::read_or_default(&locations::releases_file())
}

pub(super) fn write_store(store: &ReleaseStore) -> Result<()> {
    irori_core_io::json_store::write(&locations::releases_file(), store)
}

pub(super) static STORE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Refresh the release list (Heroic's `updateWineVersionInfos`). With
/// `fetch`, the given sources are checked as the user asked for it (failures
/// of single sources are logged, and returned when every source failed);
/// without, the cache is only pruned of entries that can no longer be used.
/// Returns the whole list.
pub async fn update_releases(fetch: bool, kinds: &[ReleaseKind]) -> Result<Vec<Release>> {
    if !fetch {
        return prune_releases().await;
    }
    refresh_releases(kinds, CheckKind::Manual).await
}

async fn prune_releases() -> Result<Vec<Release>> {
    let _guard = STORE_LOCK.lock().await;
    let mut store = read_store();
    let before = store.releases.len();
    store.releases.retain(keep_cached);
    if store.releases.len() != before {
        write_store(&store)?;
    }
    Ok(store.releases)
}

/// Check `kinds` for new releases: the feed first, then the API within the
/// budget `check` allows. A manual check fails when every source failed; an
/// automatic one falls back to the cache when it has anything.
async fn refresh_releases(kinds: &[ReleaseKind], check: CheckKind) -> Result<Vec<Release>> {
    let _guard = STORE_LOCK.lock().await;
    let mut store = read_store();
    let mut fresh = Vec::new();
    let mut fetched = Vec::new();
    let mut checked = 0;
    let mut last_err = None;
    for &kind in kinds {
        let has_current_cache = store.source_schema_current(kind)
            && store.releases.iter().any(|r| r.kind == kind.type_str());
        match check_source(kind, has_current_cache, check).await {
            Ok(list) => {
                if let Some(list) = list {
                    fresh.extend(list);
                    fetched.push(kind);
                    store
                        .source_schema
                        .insert(kind.type_str().into(), CACHE_SCHEMA_VERSION);
                }
                checked += 1;
                store
                    .fetched_at
                    .insert(kind.type_str().into(), irori_core::util::unix_now());
            }
            Err(e) => {
                tracing::warn!("{e:#}");
                last_err = Some(e);
            }
        }
    }
    if checked == 0
        && let Some(e) = last_err
        && (check == CheckKind::Manual || store.releases.is_empty())
    {
        return Err(e);
    }
    if !fetched.is_empty() {
        store.releases = merge(std::mem::take(&mut store.releases), fresh, &fetched);
    }
    if checked > 0 {
        write_store(&store)?;
    }
    Ok(store.releases)
}

/// Releases of one source, checked again (an automatic check, which keeps
/// GitHub's reserve) when the cache has none or is older than a day. Install
/// state reflects what is on disk now.
pub async fn available_releases(kind: ReleaseKind) -> Result<Vec<Release>> {
    let store = read_store();
    let fresh_enough = store.source_schema_current(kind)
        && store
            .fetched_at
            .get(kind.type_str())
            .is_some_and(|t| irori_core::util::unix_now().saturating_sub(*t) < 24 * 3600);
    let has_any = store.releases.iter().any(|r| r.kind == kind.type_str());
    let list = if has_any && fresh_enough {
        store.releases
    } else {
        match refresh_releases(&[kind], CheckKind::Automatic).await {
            Ok(list) => list,
            Err(e) if has_any => {
                tracing::warn!("{e:#}; using cached releases");
                store.releases
            }
            Err(e) => return Err(e),
        }
    };
    let mut of_kind: Vec<Release> = list
        .into_iter()
        .filter(|r| r.kind == kind.type_str())
        .map(|mut r| {
            if r.is_installed == Some(true) && !r.installed() {
                r.is_installed = Some(false);
                r.install_dir = None;
            }
            r
        })
        .collect();
    sort_releases(&mut of_kind);
    Ok(of_kind)
}

/// The newest regular non-prerelease build of `kind` in `releases` that runs on
/// this computer: never the `-latest` entry, which is replaced in place when
/// the source publishes again.
pub fn newest_numbered(releases: &[Release], kind: ReleaseKind, arch: &str) -> Option<Release> {
    let compatible = |r: &Release| {
        r.kind == kind.type_str()
            && !r.is_latest()
            && !r.download.is_empty()
            && is_compatible_download(&r.kind, &r.download, arch)
    };
    newest_matching(releases, |r| {
        compatible(r) && !r.prerelease && is_regular_version(&r.version)
    })
    .or_else(|| newest_matching(releases, |r| compatible(r) && !r.prerelease))
    .or_else(|| newest_matching(releases, compatible))
}

pub(super) fn newest_matching(
    releases: &[Release],
    mut predicate: impl FnMut(&Release) -> bool,
) -> Option<Release> {
    releases
        .iter()
        .filter(|r| predicate(r))
        .fold(None::<&Release>, |best, r| match best {
            Some(b) if b.date >= r.date => Some(b),
            _ => Some(r),
        })
        .cloned()
}

/// The newest numbered build of `kind`, checked now (the user asked for
/// it); the cached list stands in when the check fails.
pub async fn newest_release(kind: ReleaseKind) -> Result<Release> {
    let list = match update_releases(true, &[kind]).await {
        Ok(list) => list,
        Err(e) => {
            let cached = cached_releases();
            if !cached.iter().any(|r| r.kind == kind.type_str()) {
                return Err(e);
            }
            tracing::warn!("{e:#}; using cached releases");
            cached
        }
    };
    newest_numbered(&list, kind, host_arch())
        .with_context(|| format!("No {} build was found to download", kind.type_str()))
}

/// A build from Irori's Wine manager with something newer to install.
#[derive(Debug, Clone, PartialEq)]
pub struct WineUpdate {
    pub installed: Release,
    pub latest: Release,
}

/// What can be updated, one entry per source, from `releases` (newest first).
/// A release republished under its name updates in place; a newer one
/// installs beside the old build, which games keep using.
pub fn pending_updates(releases: &[Release]) -> Vec<WineUpdate> {
    let mut kinds: Vec<&str> = Vec::new();
    for r in releases {
        if !kinds.contains(&r.kind.as_str()) {
            kinds.push(&r.kind);
        }
    }
    kinds
        .into_iter()
        .filter_map(|kind| {
            let mut of_kind = releases.iter().filter(|r| r.kind == kind);
            let newest = of_kind.next()?;
            let installed = std::iter::once(newest)
                .chain(of_kind)
                .find(|r| r.is_installed == Some(true))?;
            let latest = if installed.has_update == Some(true) {
                installed
            } else if newest.date > installed.date {
                newest
            } else {
                return None;
            };
            Some(WineUpdate {
                installed: installed.clone(),
                latest: latest.clone(),
            })
        })
        .collect()
}

/// [`pending_updates`] of the sources that have a build installed. Automatic
/// checks reuse the 24 h cache; manual checks revalidate each installed source
/// via its Atom feed and ETag (`304 Not Modified` spends zero GitHub quota).
pub async fn check_updates(check: CheckKind) -> Result<Vec<WineUpdate>> {
    let mut kinds: Vec<ReleaseKind> = Vec::new();
    for kind in cached_releases()
        .iter()
        .filter(|r| r.is_installed == Some(true))
        .filter_map(Release::release_kind)
    {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let mut releases = Vec::new();
    for kind in kinds {
        if check == CheckKind::Manual {
            update_releases(true, &[kind]).await?;
        }
        releases.extend(available_releases(kind).await?);
    }
    Ok(pending_updates(&releases))
}

/// Every cached release (no network).
pub fn cached_releases() -> Vec<Release> {
    read_store().releases
}
