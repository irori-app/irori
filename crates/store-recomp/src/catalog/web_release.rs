//! Uncounted GitHub web release resolution for `RecompStore`.
//!
//! GitHub's `api.github.com` endpoint is limited to 60 unauthenticated requests
//! per hour per IP (shared across every process behind the same NAT). Recomp
//! catalog entries already carry the upstream repository, tag, and asset
//! filename or wildcard pattern, so we can resolve downloads via GitHub's
//! uncounted web routes before ever falling back to `api.github.com`:
//!
//! 1. Direct download URL from `files[os].name` (when present, carrying the
//!    catalog's SHA-256 digest).
//! 2. Release asset listing from `/<owner>/<repo>/releases/expanded_assets/<tag>`
//!    (falling back to the `/<owner>/<repo>/releases/latest` redirect when the
//!    catalog tag is missing or stale), which includes every platform build and
//!    GitHub's published `sha256:` digests.
//! 3. Direct download URL from an exact (non-wildcard) `assets[os]` filename if
//!    `expanded_assets` did not yield a match.

use std::collections::HashSet;
use std::time::Duration;

use irori_core::github_releases::CheckKind;
use irori_core::{json_store, net};
use irori_recomp_api::{
    Arch, AssetKind, BootKind, CatalogEntry, Os, ReleaseAsset, classify_asset, pick_asset,
};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};

use super::{CachedAsset, MANUAL_REUSE_SECS, ParsedRelease, RELEASE_FRESH_SECS, file_age_secs};
use crate::records::Layout;

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_EXPANDED_ASSETS_BYTES: usize = 2 * 1024 * 1024;

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['*', '?', '/', '\\'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

fn is_safe_tag(tag: &str) -> bool {
    let mut has_seg = false;
    for seg in tag.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.contains('\\')
            || seg.chars().any(char::is_control)
        {
            return false;
        }
        has_seg = true;
    }
    has_seg
}

fn web_base(layout: &Layout) -> &str {
    layout
        .github_api_base
        .as_deref()
        .unwrap_or("https://github.com")
}

fn build_direct_download_url(
    base: &str,
    owner: &str,
    repo: &str,
    tag: &str,
    name: &str,
) -> Option<String> {
    if !is_safe_asset_name(name) || !is_safe_tag(tag) {
        return None;
    }
    let mut url = reqwest::Url::parse(base).ok()?;
    {
        let mut segs = url.path_segments_mut().ok()?;
        segs.push(owner);
        segs.push(repo);
        segs.push("releases");
        segs.push("download");
        for seg in tag.split('/') {
            segs.push(seg);
        }
        segs.push(name);
    }
    Some(url.to_string())
}

fn build_expanded_assets_url(base: &str, owner: &str, repo: &str, tag: &str) -> Option<String> {
    if !is_safe_tag(tag) {
        return None;
    }
    let mut url = reqwest::Url::parse(base).ok()?;
    {
        let mut segs = url.path_segments_mut().ok()?;
        segs.push(owner);
        segs.push(repo);
        segs.push("releases");
        segs.push("expanded_assets");
        for seg in tag.split('/') {
            segs.push(seg);
        }
    }
    Some(url.to_string())
}

fn build_latest_release_url(base: &str, owner: &str, repo: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(base).ok()?;
    {
        let mut segs = url.path_segments_mut().ok()?;
        segs.push(owner);
        segs.push(repo);
        segs.push("releases");
        segs.push("latest");
    }
    Some(url.to_string())
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.trim().rsplit_once('/')?;
    total.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

fn header_content_length(resp: &reqwest::Response) -> Option<u64> {
    resp.content_length().filter(|&n| n > 0).or_else(|| {
        resp.headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&n| n > 0)
    })
}

async fn probe_remote_asset_size(url: &str) -> Option<u64> {
    let client = irori_core::http::client();
    if let Ok(resp) = client.head(url).timeout(PROBE_TIMEOUT).send().await {
        if resp.status().is_success()
            && let Some(len) = header_content_length(&resp)
        {
            return Some(len);
        }
        if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::GONE) {
            return None;
        }
    }

    let resp = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if resp.status() == StatusCode::PARTIAL_CONTENT {
        return resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total);
    }
    if resp.status().is_success() {
        return header_content_length(&resp);
    }
    None
}

async fn resolve_direct_filename(
    layout: &Layout,
    owner: &str,
    repo: &str,
    tag: &str,
    name: &str,
    sha256: Option<String>,
    boot_kind: Option<BootKind>,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind)> {
    let kind = classify_asset(name, boot_kind);
    if kind == AssetKind::Unsupported {
        return None;
    }
    let download_url = build_direct_download_url(web_base(layout), owner, repo, tag, name)?;
    let size = probe_remote_asset_size(&download_url).await?;

    let html_url = format!("https://github.com/{owner}/{repo}/releases/tag/{tag}");
    let asset = ReleaseAsset {
        name: name.to_owned(),
        download_url: download_url.clone(),
        size,
        sha256: sha256.clone(),
    };
    let release = ParsedRelease {
        tag_name: tag.to_owned(),
        name: None,
        html_url: Some(html_url),
        body: None,
        prerelease: false,
        assets: vec![CachedAsset {
            name: name.to_owned(),
            browser_download_url: download_url,
            size,
            sha256,
        }],
    };
    Some((release, asset, kind))
}

/// Resolve a GitHub release asset directly from `pc-catalog.json`'s `tag` and
/// `files[os].name` using GitHub's uncounted web/CDN download route, avoiding
/// `api.github.com`'s 60 req/hr rate limit completely.
///
/// Returns `None` when the entry lacks an exact `files[os].name` entry, when
/// working offline, or if the direct URL does not respond with a valid file.
pub async fn resolve_direct_catalog_asset(
    layout: &Layout,
    entry: &CatalogEntry,
    os: Os,
    boot_kind: Option<BootKind>,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind)> {
    if net::working_offline() {
        return None;
    }
    let (owner, repo) = entry.github_repo()?;
    let tag = entry.tag_for_os(os)?;
    let file_digest = entry.files.get(os.catalog_key())?;
    if file_digest.is_blocked_unverified() {
        tracing::debug!(
            "skipping unverified direct RecompLauncher asset for {} ({:?}): scan={:?}",
            entry.id,
            os,
            file_digest.scan
        );
        return None;
    }
    let name = file_digest
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let sha256 = file_digest
        .sha256
        .as_deref()
        .map(str::trim)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    resolve_direct_filename(layout, owner, repo, tag, name, sha256, boot_kind).await
}

/// Direct-download fallback using an exact (non-wildcard) `entry.assets[os]`
/// filename when `files[os]` is absent and `expanded_assets` did not succeed.
pub async fn resolve_direct_assets_entry(
    layout: &Layout,
    entry: &CatalogEntry,
    os: Os,
    boot_kind: Option<BootKind>,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind)> {
    if net::working_offline() {
        return None;
    }
    let (owner, repo) = entry.github_repo()?;
    let tag = entry.tag_for_os(os)?;
    let name = entry
        .assets
        .get(os.catalog_key())
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| is_safe_asset_name(s))?;
    resolve_direct_filename(layout, owner, repo, tag, name, None, boot_kind).await
}

/// Resolve a GitHub release and select the matching asset via GitHub's
/// uncounted web routes (`releases/expanded_assets/<tag>` and the
/// `releases/latest` redirect), reusing the per-repo disk cache when fresh.
///
/// Covers entries that omit `files[os]` (common on Linux and macOS) or use
/// wildcard patterns in `assets[os]`, while also extracting GitHub's published
/// `sha256:` digests from the asset rows.
pub async fn resolve_web_release(
    layout: &Layout,
    entry: &CatalogEntry,
    os: Os,
    boot_kind: Option<BootKind>,
    check: CheckKind,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind)> {
    if net::working_offline() {
        return None;
    }
    let (owner, repo) = entry.github_repo()?;
    let pattern = entry.assets.get(os.catalog_key()).map(String::as_str);
    let cache_path = layout.release_cache_file(owner, repo);
    let cached: Option<ParsedRelease> = json_store::read(&cache_path).ok().flatten();
    let reuse_ttl = match check {
        CheckKind::Automatic => RELEASE_FRESH_SECS,
        CheckKind::Manual => MANUAL_REUSE_SECS,
    };

    if file_age_secs(&cache_path).is_some_and(|age| age < reuse_ttl)
        && let Some(mut rel) = cached.clone()
        && let Some((asset, kind)) =
            pick_and_probe_release(&mut rel, pattern, os, boot_kind, &cache_path).await
    {
        return Some((rel, asset, kind));
    }

    let catalog_tag = entry.tag_for_os(os).filter(|t| is_safe_tag(t));

    let base = web_base(layout);
    let mut parsed = if let Some(tag) = catalog_tag {
        fetch_expanded_assets(base, owner, repo, tag).await
    } else {
        None
    };

    if parsed.is_none()
        && let Some(latest_tag) = resolve_latest_tag(base, owner, repo).await
        && catalog_tag.is_none_or(|t| t != latest_tag)
    {
        parsed = fetch_expanded_assets(base, owner, repo, &latest_tag).await;
    }

    let mut release = parsed?;
    // Preserve any cached release title/changelog when updating the same tag.
    if let Some(prev) = cached
        && prev.tag_name == release.tag_name
    {
        if release.name.is_none() {
            release.name = prev.name;
        }
        if release.body.is_none() {
            release.body = prev.body;
        }
    }

    let (asset, kind) =
        pick_and_probe_release(&mut release, pattern, os, boot_kind, &cache_path).await?;
    Some((release, asset, kind))
}

async fn pick_and_probe_release(
    release: &mut ParsedRelease,
    pattern: Option<&str>,
    os: Os,
    boot_kind: Option<BootKind>,
    cache_path: &std::path::Path,
) -> Option<(ReleaseAsset, AssetKind)> {
    let assets = release.release_assets();
    let picked = pick_asset(&assets, pattern, os, Arch::current(), boot_kind)?;
    let mut asset = picked.asset.clone();
    let kind = picked.kind;
    let mut updated_cache = false;

    if asset.size == 0 {
        let size = probe_remote_asset_size(&asset.download_url).await?;
        asset.size = size;
        if let Some(entry) = release
            .assets
            .iter_mut()
            .find(|a| a.browser_download_url == asset.download_url)
        {
            entry.size = size;
        }
        updated_cache = true;
    }

    if updated_cache && let Err(e) = json_store::write_compact(cache_path, release) {
        tracing::warn!("saving Recomp web release cache: {e:#}");
    }
    Some((asset, kind))
}

async fn resolve_latest_tag(base: &str, owner: &str, repo: &str) -> Option<String> {
    let base_url = reqwest::Url::parse(base).ok()?;
    let url = build_latest_release_url(base, owner, repo)?;
    let resp = irori_core::http::client()
        .head(&url)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if resp.url().host_str() != base_url.host_str() {
        return None;
    }
    extract_tag_from_redirect_path(resp.url().path())
}

async fn fetch_expanded_assets(
    base: &str,
    owner: &str,
    repo: &str,
    tag: &str,
) -> Option<ParsedRelease> {
    let base_url = reqwest::Url::parse(base).ok()?;
    let url = build_expanded_assets_url(base, owner, repo, tag)?;
    let resp = irori_core::http::client()
        .get(&url)
        .header("Accept", "text/html")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if resp.url().host_str() != base_url.host_str() {
        return None;
    }
    let final_url = resp.url().clone();
    let effective_repo = extract_owner_repo_from_path(final_url.path());
    let html = read_bounded_utf8(resp, MAX_EXPANDED_ASSETS_BYTES).await?;
    let assets = parse_expanded_assets_html(&html, &base_url, owner, repo, effective_repo.as_ref());
    if assets.is_empty() {
        return None;
    }
    let (html_owner, html_repo) = effective_repo
        .as_ref()
        .map_or((owner, repo), |(o, r)| (o.as_str(), r.as_str()));
    Some(ParsedRelease {
        tag_name: tag.to_owned(),
        name: None,
        html_url: Some(format!(
            "https://github.com/{html_owner}/{html_repo}/releases/tag/{tag}"
        )),
        body: None,
        prerelease: false,
        assets,
    })
}

async fn read_bounded_utf8(mut resp: reqwest::Response, max_bytes: usize) -> Option<String> {
    if resp.content_length().is_some_and(|n| n > max_bytes as u64) {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_owner_repo_from_path(path: &str) -> Option<(String, String)> {
    let mut segs = path.split('/').filter(|s| !s.is_empty());
    let owner = segs.next()?.to_owned();
    let repo = segs.next()?.to_owned();
    let releases = segs.next()?;
    if !releases.eq_ignore_ascii_case("releases") {
        return None;
    }
    Some((owner, repo))
}

fn extract_tag_from_redirect_path(path: &str) -> Option<String> {
    let (_, raw_tag) = path.split_once("/releases/tag/")?;
    let trimmed = raw_tag.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let decoded = percent_decode_utf8(trimmed);
    is_safe_tag(&decoded).then_some(decoded)
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(&h1), Some(&h2)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(hi), Some(lo)) = (hex_nibble(h1), hex_nibble(h2))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_expanded_assets_html(
    html: &str,
    base_url: &reqwest::Url,
    owner: &str,
    repo: &str,
    effective_repo: Option<&(String, String)>,
) -> Vec<CachedAsset> {
    let mut seen = HashSet::new();
    let mut assets = Vec::new();

    // GitHub renders each release asset inside its own `<li ...>...</li>` row
    // along with its optional `sha256:<64 hex>` digest.
    let mut cursor = html;
    while let Some(after_open) = find_li_open(cursor).and_then(|s| cursor.get(s..)) {
        let Some(li_end_rel) = find_ascii_case_insensitive(after_open, "</li>") else {
            break;
        };
        let Some(row) = after_open.get(..li_end_rel) else {
            break;
        };
        cursor = after_open.get(li_end_rel + 5..).unwrap_or("");

        if let Some(asset) = extract_row_asset(row, base_url, owner, repo, effective_repo)
            && seen.insert(asset.browser_download_url.clone())
        {
            assets.push(asset);
        }
    }

    if !assets.is_empty() {
        return assets;
    }

    // Fallback: scan all href attributes if the markup does not wrap rows in `<li>`.
    for href in iter_hrefs(html) {
        if let Some((name, url)) =
            resolve_download_href(href, base_url, owner, repo, effective_repo)
            && seen.insert(url.clone())
        {
            assets.push(CachedAsset {
                name,
                browser_download_url: url,
                size: 0,
                sha256: None,
            });
        }
    }
    assets
}

fn find_li_open(s: &str) -> Option<usize> {
    let mut offset = 0;
    while let Some(pos) = s
        .get(offset..)
        .and_then(|tail| find_ascii_case_insensitive(tail, "<li"))
    {
        let abs = offset + pos;
        let next = s.as_bytes().get(abs + 3).copied();
        if matches!(next, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
            return Some(abs);
        }
        offset = abs + 3;
    }
    None
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

fn extract_row_asset(
    row: &str,
    base_url: &reqwest::Url,
    owner: &str,
    repo: &str,
    effective_repo: Option<&(String, String)>,
) -> Option<CachedAsset> {
    let (name, download_url) = iter_hrefs(row)
        .find_map(|href| resolve_download_href(href, base_url, owner, repo, effective_repo))?;
    let sha256 = extract_sha256_in_fragment(row);
    Some(CachedAsset {
        name,
        browser_download_url: download_url,
        size: 0,
        sha256,
    })
}

fn iter_hrefs(html: &str) -> impl Iterator<Item = &str> {
    let mut rest = html;
    std::iter::from_fn(move || {
        while let Some(pos) = find_ascii_case_insensitive(rest, "href=") {
            let after_eq = rest.get(pos + 5..).unwrap_or("");
            let trimmed = after_eq.trim_start();
            if let Some((q, inner)) = trimmed
                .strip_prefix('"')
                .map(|s| ('"', s))
                .or_else(|| trimmed.strip_prefix('\'').map(|s| ('\'', s)))
            {
                if let Some((href, tail)) = inner.split_once(q) {
                    rest = tail;
                    return Some(href);
                }
                rest = "";
                return None;
            }
            rest = after_eq;
        }
        None
    })
}

fn resolve_download_href(
    raw_href: &str,
    base_url: &reqwest::Url,
    owner: &str,
    repo: &str,
    effective_repo: Option<&(String, String)>,
) -> Option<(String, String)> {
    let href = raw_href.trim().replace("&amp;", "&");
    if !href.contains("/releases/download/") {
        return None;
    }
    let resolved = base_url.join(&href).ok()?;
    if !matches!(resolved.scheme(), "http" | "https") {
        return None;
    }
    if resolved.host_str() != base_url.host_str() {
        return None;
    }
    let segs: Vec<&str> = resolved.path_segments()?.collect();
    if segs.len() < 6 {
        return None;
    }
    let [
        seg_owner,
        seg_repo,
        seg_releases,
        seg_download,
        ..,
        encoded_name,
    ] = segs.as_slice()
    else {
        return None;
    };
    let matches_original =
        seg_owner.eq_ignore_ascii_case(owner) && seg_repo.eq_ignore_ascii_case(repo);
    let matches_effective = effective_repo.is_some_and(|(o, r)| {
        seg_owner.eq_ignore_ascii_case(o) && seg_repo.eq_ignore_ascii_case(r)
    });
    if !(matches_original || matches_effective) {
        return None;
    }
    if !seg_releases.eq_ignore_ascii_case("releases")
        || !seg_download.eq_ignore_ascii_case("download")
    {
        return None;
    }
    let decoded_name = percent_decode_utf8(encoded_name);
    if !is_safe_asset_name(&decoded_name) {
        return None;
    }
    Some((decoded_name, resolved.to_string()))
}

fn extract_sha256_in_fragment(fragment: &str) -> Option<String> {
    let mut rest = fragment;
    while let Some(pos) = find_ascii_case_insensitive(rest, "sha256:") {
        let after = rest.get(pos + 7..).unwrap_or("");
        if let Some(candidate) = after.get(..64) {
            let next_is_hex = after.as_bytes().get(64).is_some_and(u8::is_ascii_hexdigit);
            if !next_is_hex && candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(candidate.to_ascii_lowercase());
            }
        }
        rest = after;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_expanded_assets_rows_and_digests() {
        let html = r#"
        <ul data-view-component="true">
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage">
              <span>devilutionx-linux-x86_64.appimage</span>
            </a>
            <span class="Truncate-text">sha256:38a88b3e1f127ec8436949a1766937838ba6596a15686773c69c7e0482816c61</span>
          </li>
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/releases/download/1.5.5/My%20Game%20Linux.zip">
              <span>My Game Linux.zip</span>
            </a>
          </li>
          <li class="Box-row">
            <a href="/diasurgical/DevilutionX/archive/refs/tags/1.5.5.zip">Source code (zip)</a>
          </li>
          <li class="Box-row">
            <a href="https://evil.example/diasurgical/DevilutionX/releases/download/1.5.5/fake.zip">Fake</a>
          </li>
          <li class="Box-row">
            <a href="/other-org/DevilutionX/releases/download/1.5.5/other.zip">Other</a>
          </li>
        </ul>
        "#;
        let base = reqwest::Url::parse("https://github.com").unwrap();
        let assets = parse_expanded_assets_html(html, &base, "diasurgical", "devilutionx", None);
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].name, "devilutionx-linux-x86_64.appimage");
        assert_eq!(
            assets[0].browser_download_url,
            "https://github.com/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage"
        );
        assert_eq!(
            assets[0].sha256.as_deref(),
            Some("38a88b3e1f127ec8436949a1766937838ba6596a15686773c69c7e0482816c61")
        );
        assert_eq!(assets[1].name, "My Game Linux.zip");
        assert_eq!(assets[1].sha256, None);
    }

    #[test]
    fn accepts_transferred_repo_links_from_redirected_path() {
        let html = r#"
        <ul>
          <li>
            <a href="/new-org/new-repo/releases/download/v2.0/port-linux.tar.gz">port-linux.tar.gz</a>
          </li>
        </ul>
        "#;
        let base = reqwest::Url::parse("https://github.com").unwrap();
        let effective =
            extract_owner_repo_from_path("/new-org/new-repo/releases/expanded_assets/v2.0");
        let assets =
            parse_expanded_assets_html(html, &base, "old-org", "old-repo", effective.as_ref());
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].name, "port-linux.tar.gz");
    }

    #[test]
    fn extracts_and_decodes_tag_from_latest_redirect() {
        assert_eq!(
            extract_tag_from_redirect_path("/diasurgical/DevilutionX/releases/tag/1.5.5")
                .as_deref(),
            Some("1.5.5")
        );
        assert_eq!(
            extract_tag_from_redirect_path("/org/repo/releases/tag/v1.0%2Bhotfix/").as_deref(),
            Some("v1.0+hotfix")
        );
        assert_eq!(
            extract_tag_from_redirect_path("/org/repo/releases/tag/release/1.2").as_deref(),
            Some("release/1.2")
        );
        assert_eq!(extract_tag_from_redirect_path("/org/repo/releases"), None);
        assert_eq!(
            extract_tag_from_redirect_path("/org/repo/releases/tag/..%2Fevil"),
            None
        );
    }
}
