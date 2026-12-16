//! On-demand Thunderstore package detail fetching (metadata, versions, README,
//! changelog, categories, and website/source URL).

use anyhow::{Context as _, Result};
use serde_json::Value;

use super::{get_json, is_trusted_download_url, validate_segment, validate_version};

/// One version of a Thunderstore package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageVersion {
    pub version: String,
    pub download_url: String,
    pub file_size: u64,
    pub date_created: Option<String>,
    pub downloads: u64,
}

/// Full on-demand details for one Thunderstore package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDetail {
    pub namespace: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub readme_markdown: Option<String>,
    pub changelog_markdown: Option<String>,
    pub website_url: Option<String>,
    pub date_created: Option<String>,
    pub date_updated: Option<String>,
    pub file_size: u64,
    pub categories: Vec<String>,
    /// `Namespace-Name-1.2.3`.
    pub dependencies: Vec<String>,
    pub versions: Vec<PackageVersion>,
}

fn short_iso_date(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    let date = trimmed.get(..10)?;
    (date.len() == 10 && date.as_bytes().get(4) == Some(&b'-')).then(|| date.to_string())
}

fn extract_categories(body: &Value, community: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |name: &str| {
        let trimmed = name.trim();
        if !trimmed.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    };
    if let Some(listings) = body.get("community_listings").and_then(Value::as_array) {
        let preferred = community.and_then(|c| {
            listings.iter().find(|l| {
                l.get("community")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.eq_ignore_ascii_case(c))
            })
        });
        let source_listing = preferred.or_else(|| listings.first());
        if let Some(cats) = source_listing
            .and_then(|l| l.get("categories"))
            .and_then(Value::as_array)
        {
            for c in cats {
                if let Some(s) = c.as_str() {
                    push(s);
                } else if let Some(s) = c.get("name").and_then(Value::as_str) {
                    push(s);
                }
            }
        }
    }
    out
}

pub(crate) fn parse_package_detail(body: &Value, community: Option<&str>) -> Option<PackageDetail> {
    let latest = body.get("latest")?;
    let s = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let namespace = s(body, "namespace")?;
    let name = s(body, "name")?;
    let version = s(latest, "version_number").unwrap_or_default();
    let download_url = s(latest, "download_url")?;
    if !is_trusted_download_url(&download_url) {
        return None;
    }
    let file_size = latest.get("file_size").and_then(Value::as_u64).unwrap_or(0);
    let website_url = s(latest, "website_url")
        .or_else(|| s(body, "website_url"))
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    let dependencies = latest
        .get("dependencies")
        .and_then(Value::as_array)
        .map(|d| {
            d.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let latest_date = short_iso_date(latest.get("date_created").and_then(Value::as_str));
    let mut versions = vec![PackageVersion {
        version: version.clone(),
        download_url,
        file_size,
        date_created: latest_date.clone(),
        downloads: latest.get("downloads").and_then(Value::as_u64).unwrap_or(0),
    }];
    if let Some(arr) = body.get("versions").and_then(Value::as_array) {
        let mut parsed = Vec::new();
        for v in arr.iter().take(25) {
            let Some(ver) = s(v, "version_number") else {
                continue;
            };
            let Some(url) = s(v, "download_url").filter(|u| is_trusted_download_url(u)) else {
                continue;
            };
            parsed.push(PackageVersion {
                version: ver,
                download_url: url,
                file_size: v.get("file_size").and_then(Value::as_u64).unwrap_or(0),
                date_created: short_iso_date(v.get("date_created").and_then(Value::as_str)),
                downloads: v.get("downloads").and_then(Value::as_u64).unwrap_or(0),
            });
        }
        if !parsed.is_empty() {
            versions = parsed;
        }
    }

    Some(PackageDetail {
        namespace,
        name,
        version,
        description: s(latest, "description").unwrap_or_default(),
        readme_markdown: None,
        changelog_markdown: None,
        website_url,
        date_created: short_iso_date(body.get("date_created").and_then(Value::as_str))
            .or(latest_date),
        date_updated: short_iso_date(body.get("date_updated").and_then(Value::as_str)),
        file_size,
        categories: extract_categories(body, community),
        dependencies,
        versions,
    })
}

fn parse_markdown_doc(v: &Value) -> Option<String> {
    ["markdown", "html"].into_iter().find_map(|k| {
        v.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

fn parse_cyberstorm_versions(
    v: &Value,
    namespace: &str,
    name: &str,
    base: &str,
) -> Vec<PackageVersion> {
    let arr = v
        .as_array()
        .or_else(|| v.get("results").and_then(Value::as_array));
    let Some(arr) = arr else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr.iter().take(25) {
        let Some(ver) = item
            .get("version_number")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| validate_version(s).is_ok())
        else {
            continue;
        };
        let dl = match item.get("download_url").and_then(Value::as_str) {
            Some(explicit) if !explicit.trim().is_empty() => {
                let u = explicit.trim();
                is_trusted_download_url(u).then(|| u.to_string())
            }
            _ => {
                let candidate = format!(
                    "{}/package/download/{namespace}/{name}/{ver}/",
                    base.trim_end_matches('/')
                );
                is_trusted_download_url(&candidate).then_some(candidate)
            }
        };
        let Some(dl) = dl else {
            continue;
        };
        out.push(PackageVersion {
            version: ver.to_string(),
            download_url: dl,
            file_size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            date_created: short_iso_date(item.get("datetime_created").and_then(Value::as_str)),
            downloads: item
                .get("download_count")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        });
    }
    out
}

/// Fetch full package metadata, README, changelog, and version history on demand.
pub async fn package_detail(
    base: &str,
    community: Option<&str>,
    namespace: &str,
    name: &str,
) -> Result<PackageDetail> {
    validate_segment(namespace, "namespace")?;
    validate_segment(name, "name")?;
    let base = base.trim_end_matches('/');
    let pkg_url = format!("{base}/api/experimental/package/{namespace}/{name}/");
    let body: Value = get_json(&pkg_url).await?;
    let mut detail = parse_package_detail(&body, community)
        .context("Thunderstore's package details were not understood")?;

    if validate_version(&detail.version).is_ok() {
        let readme_url = format!(
            "{base}/api/cyberstorm/package/{namespace}/{name}/v/{}/readme/",
            detail.version
        );
        let changelog_url = format!(
            "{base}/api/cyberstorm/package/{namespace}/{name}/v/{}/changelog/",
            detail.version
        );
        let versions_url = format!("{base}/api/cyberstorm/package/{namespace}/{name}/v/");
        let (readme_res, changelog_res, versions_res) = tokio::join!(
            get_json::<Value>(&readme_url),
            get_json::<Value>(&changelog_url),
            get_json::<Value>(&versions_url),
        );
        if let Ok(v) = readme_res {
            detail.readme_markdown = parse_markdown_doc(&v);
        }
        if let Ok(v) = changelog_res {
            detail.changelog_markdown = parse_markdown_doc(&v);
        }
        if let Ok(v) = versions_res {
            let parsed = parse_cyberstorm_versions(&v, namespace, name, base);
            if !parsed.is_empty() {
                detail.versions = parsed;
            }
        }
    }

    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};

    #[tokio::test]
    async fn fetches_package_detail_readme_changelog_and_versions() {
        let server = TestServer::start(|req| match req.path.as_str() {
            "/api/experimental/package/Soverlord/BetterUI/" => Resp::json(serde_json::json!({
                "namespace": "Soverlord",
                "name": "BetterUI",
                "date_created": "2023-08-12T10:00:00Z",
                "date_updated": "2026-12-11T15:00:00Z",
                "community_listings": [{
                    "community": "20-minutes-till-dawn",
                    "categories": ["UI & HUD", "Client-Side"]
                }],
                "latest": {
                    "version_number": "1.2.0",
                    "description": "Short summary",
                    "download_url": "https://thunderstore.io/package/download/Soverlord/BetterUI/1.2.0/",
                    "file_size": 1468006,
                    "website_url": "https://github.com/example/betterui",
                    "dependencies": ["BepInExPackMTD-BepInExPack_20MTD-5.4.2100"]
                }
            })),
            "/api/cyberstorm/package/Soverlord/BetterUI/v/1.2.0/readme/" => {
                Resp::json(serde_json::json!({ "markdown": "# BetterUI\nDetailed stats." }))
            }
            "/api/cyberstorm/package/Soverlord/BetterUI/v/1.2.0/changelog/" => {
                Resp::json(serde_json::json!({ "markdown": "## 1.2.0\n- Synergy highlights" }))
            }
            "/api/cyberstorm/package/Soverlord/BetterUI/v/" => Resp::json(serde_json::json!([
                {
                    "version_number": "1.2.0",
                    "size": 1468006,
                    "datetime_created": "2026-12-11T15:00:00Z",
                    "download_count": 12000
                },
                {
                    "version_number": "1.1.2",
                    "size": 1300000,
                    "datetime_created": "2026-08-19T12:00:00Z",
                    "download_count": 9000
                }
            ])),
            _ => Resp::status(404),
        });

        let detail = package_detail(
            &server.base(),
            Some("20-minutes-till-dawn"),
            "Soverlord",
            "BetterUI",
        )
        .await
        .unwrap();
        assert_eq!(detail.version, "1.2.0");
        assert_eq!(
            detail.readme_markdown.as_deref(),
            Some("# BetterUI\nDetailed stats.")
        );
        assert_eq!(
            detail.changelog_markdown.as_deref(),
            Some("## 1.2.0\n- Synergy highlights")
        );
        assert_eq!(detail.categories, vec!["UI & HUD", "Client-Side"]);
        assert_eq!(detail.versions.len(), 2);
        assert_eq!(detail.versions[1].version, "1.1.2");
        assert_eq!(
            detail.website_url.as_deref(),
            Some("https://github.com/example/betterui")
        );
    }

    #[test]
    fn parse_markdown_doc_falls_back_to_html_when_markdown_null_or_empty() {
        let null_md = serde_json::json!({ "markdown": null, "html": "<p>Fallback</p>" });
        assert_eq!(
            parse_markdown_doc(&null_md).as_deref(),
            Some("<p>Fallback</p>")
        );

        let empty_md = serde_json::json!({ "markdown": "   ", "html": "<p>HTML body</p>" });
        assert_eq!(
            parse_markdown_doc(&empty_md).as_deref(),
            Some("<p>HTML body</p>")
        );

        let present = serde_json::json!({ "markdown": "# Real", "html": "<p>Ignored</p>" });
        assert_eq!(parse_markdown_doc(&present).as_deref(), Some("# Real"));
    }

    #[test]
    fn parse_cyberstorm_versions_rejects_traversal_and_untrusted_urls() {
        let body = serde_json::json!([
            {
                "version_number": "../1.0.0",
                "download_url": "https://thunderstore.io/package/download/a/b/1.0.0/"
            },
            {
                "version_number": "1.0.0",
                "download_url": "https://evil.example/payload.zip"
            },
            {
                "version_number": "1.1.0",
                "download_url": "https://thunderstore.io/package/download/a/b/1.1.0/"
            }
        ]);
        let versions = parse_cyberstorm_versions(&body, "a", "b", "https://thunderstore.io");
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].version, "1.1.0");
    }
}
