//! Backend facade for Gaming news RSS/Atom feeds, Reader Mode, and keyless
//! Steam weekly releases. Respects offline mode and never polls in the background.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use irori_core::{Event, Paths, cmd_spec::CancellationToken};
use irori_core_io::json_store;
use irori_extensions::FeedItemRecord;
use irori_extras::news_feeds::{
    self, ArticleContent, FeedArticle, FeedFetchResult, NewsFeedsConfig,
};
use irori_steam_api::releases::MAJOR_EA_GRADUATION_REVIEWS;
use irori_steam_api::{ReleaseFeedKind, SteamError, StoreReleaseItem};
use serde::{Deserialize, Serialize};

use crate::Svc;

/// Steam weekly release cache stays fresh for 6 hours.
const RELEASES_TTL_SECS: u64 = 6 * 60 * 60;
/// Bump when Steam release query semantics change so stale disk caches refresh immediately.
const RELEASES_CACHE_VERSION: u32 = 3;
/// Counts requested per Steam release query bucket.
const RECENT_RELEASES_COUNT: u32 = 35;
const UPCOMING_WISHLIST_COUNT: u32 = 60;
const UPCOMING_PREORDER_COUNT: u32 = 25;
const EA_GRADUATIONS_COUNT: u32 = 30;

/// Combined New this week + Coming soon snapshot for `Stores -> News -> Releases`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleasesSnapshot {
    pub new_this_week: Vec<StoreReleaseItem>,
    pub coming_soon: Vec<StoreReleaseItem>,
    pub offline: bool,
    pub rate_limited: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedReleases {
    schema_version: u32,
    fetched_at: u64,
    new_this_week: Vec<StoreReleaseItem>,
    coming_soon: Vec<StoreReleaseItem>,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn releases_country(setting: &str) -> String {
    let trimmed = setting.trim();
    if trimmed.len() == 2 && trimmed.chars().all(|c| c.is_ascii_alphabetic()) {
        trimmed.to_ascii_uppercase()
    } else {
        "US".to_string()
    }
}

fn releases_cache_path(country: &str) -> PathBuf {
    Paths::get()
        .cache
        .join("news")
        .join(format!("releases-{}.json", country.to_ascii_lowercase()))
}

fn read_cached_releases(country: &str) -> Option<CachedReleases> {
    let mut cached: CachedReleases = json_store::read(&releases_cache_path(country))
        .ok()
        .flatten()?;
    let now = now_unix();
    cached.new_this_week =
        irori_steam_api::releases::filter_release_window(cached.new_this_week, now);
    cached.coming_soon = irori_steam_api::releases::filter_release_window(cached.coming_soon, now);
    Some(cached)
}

fn write_cached_releases(country: &str, payload: &CachedReleases) {
    if let Err(e) = json_store::write(&releases_cache_path(country), payload) {
        tracing::warn!("saving Steam releases cache: {e:#}");
    }
}

fn is_releases_fresh(cached: &CachedReleases, now: u64) -> bool {
    cached.schema_version == RELEASES_CACHE_VERSION
        && now.saturating_sub(cached.fetched_at) < Duration::from_secs(RELEASES_TTL_SECS).as_secs()
}

/// Merge Steam release buckets into `(new_this_week, coming_soon)` in priority order
/// and deduplicate by `appid`, so headline pre-orders and major 1.0 launches rank
/// first on their release day, followed by most-wishlisted upcoming titles,
/// notable Early Access graduations, and recent top sellers.
fn merge_release_buckets(
    recent: Vec<StoreReleaseItem>,
    preorders: Vec<StoreReleaseItem>,
    wishlisted: Vec<StoreReleaseItem>,
    ea_graduations: Vec<StoreReleaseItem>,
) -> (Vec<StoreReleaseItem>, Vec<StoreReleaseItem>) {
    let (ea_upcoming, ea_recent): (Vec<_>, Vec<_>) = ea_graduations
        .into_iter()
        .partition(|item| item.is_coming_soon);
    let (ea_up_major, ea_up_other): (Vec<_>, Vec<_>) = ea_upcoming
        .into_iter()
        .partition(|item| item.review_count.unwrap_or(0) >= MAJOR_EA_GRADUATION_REVIEWS);
    let (ea_rec_major, ea_rec_other): (Vec<_>, Vec<_>) = ea_recent
        .into_iter()
        .partition(|item| item.review_count.unwrap_or(0) >= MAJOR_EA_GRADUATION_REVIEWS);

    let mut seen = HashSet::new();
    let mut push_unique = |target: &mut Vec<StoreReleaseItem>, items: Vec<StoreReleaseItem>| {
        for item in items {
            if seen.insert(item.appid) {
                target.push(item);
            }
        }
    };

    let mut coming_soon = Vec::with_capacity(
        preorders.len() + ea_up_major.len() + wishlisted.len() + ea_up_other.len(),
    );
    push_unique(&mut coming_soon, preorders);
    push_unique(&mut coming_soon, ea_up_major);
    push_unique(&mut coming_soon, wishlisted);
    push_unique(&mut coming_soon, ea_up_other);

    let mut new_this_week =
        Vec::with_capacity(ea_rec_major.len() + recent.len() + ea_rec_other.len());
    push_unique(&mut new_this_week, ea_rec_major);
    push_unique(&mut new_this_week, recent);
    push_unique(&mut new_this_week, ea_rec_other);

    (new_this_week, coming_soon)
}

impl Svc<'_> {
    /// Read the saved RSS/Atom feed preferences (`<config>/news-feeds.json`).
    pub fn news_feeds_config(&self) -> NewsFeedsConfig {
        news_feeds::load_config()
    }

    /// Save updated RSS/Atom feed preferences and notify the UI.
    pub fn save_news_feeds_config(&self, cfg: NewsFeedsConfig) -> Result<()> {
        news_feeds::save_config(&cfg)?;
        self.bus.emit(Event::NewsChanged);
        Ok(())
    }

    /// Read cached gaming news articles from disk without any network call.
    pub async fn cached_gaming_news(&self) -> Vec<FeedArticle> {
        let cfg = news_feeds::load_config();
        crate::news_progressive::fetch_cached_feeds(&cfg).await
    }

    /// Refresh enabled gaming news RSS/Atom feeds. Returns cached articles when
    /// offline or in isolated test mode.
    pub async fn refresh_gaming_news(&self, force: bool) -> FeedFetchResult {
        self.refresh_gaming_news_with_preview(force, None).await
    }

    pub async fn refresh_gaming_news_with_preview(
        &self,
        force: bool,
        preview: Option<tokio::sync::oneshot::Sender<Vec<FeedArticle>>>,
    ) -> FeedFetchResult {
        let cfg = news_feeds::load_config();
        if self.working_offline() || self.is_isolated() {
            return FeedFetchResult {
                articles: crate::news_progressive::fetch_cached_feeds(&cfg).await,
                failed_sources: Vec::new(),
            };
        }
        let (mut result, ext_items) = futures::join!(
            crate::news_progressive::fetch_feeds_with_preview(&cfg, force, preview),
            self.ext_host
                .fetch_feed_items(false, CancellationToken::new()),
        );
        if !ext_items.is_empty() {
            result.articles = merge_extension_feed_items(result.articles, ext_items);
        }
        self.bus.emit(Event::NewsChanged);
        result
    }

    /// Load readable HTML for one article on demand, falling back to its RSS
    /// summary immediately when offline or if the site refuses extraction.
    pub async fn read_gaming_article(&self, article: &FeedArticle) -> ArticleContent {
        if self.working_offline() || self.is_isolated() {
            return news_feeds::fallback_article_content(
                &article.url,
                &article.title,
                &article.body_html,
                article.image_url.as_deref(),
            );
        }
        news_feeds::fetch_reader_article(
            &article.url,
            &article.title,
            &article.body_html,
            article.image_url.as_deref(),
        )
        .await
    }

    /// Read cached Steam weekly releases from disk without any network call.
    pub fn cached_store_releases(&self) -> ReleasesSnapshot {
        let country = releases_country(&self.settings.app().deals_region);
        let cached = read_cached_releases(&country).unwrap_or_default();
        ReleasesSnapshot {
            new_this_week: cached.new_this_week,
            coming_soon: cached.coming_soon,
            offline: self.working_offline(),
            rate_limited: false,
        }
    }

    /// Refresh Steam New this week + Coming soon releases with 6-hour disk
    /// cache. Preserves cached releases offline or on HTTP 429.
    pub async fn refresh_store_releases(&self, force: bool) -> Result<ReleasesSnapshot> {
        let country = releases_country(&self.settings.app().deals_region);
        let cached = read_cached_releases(&country);
        let now = now_unix();

        if !force
            && let Some(c) = cached.as_ref()
            && is_releases_fresh(c, now)
        {
            return Ok(ReleasesSnapshot {
                new_this_week: c.new_this_week.clone(),
                coming_soon: c.coming_soon.clone(),
                offline: false,
                rate_limited: false,
            });
        }

        if self.working_offline() || self.is_isolated() {
            let c = cached.unwrap_or_default();
            return Ok(ReleasesSnapshot {
                new_this_week: c.new_this_week,
                coming_soon: c.coming_soon,
                offline: self.working_offline(),
                rate_limited: false,
            });
        }

        let client = self.steam_client()?;
        let (new_res, pre_res, wish_res, ea_res) = futures::join!(
            client.store_releases(
                ReleaseFeedKind::NewThisWeek,
                &country,
                "english",
                RECENT_RELEASES_COUNT,
            ),
            client.store_releases(
                ReleaseFeedKind::ComingSoonPreorders,
                &country,
                "english",
                UPCOMING_PREORDER_COUNT,
            ),
            client.store_releases(
                ReleaseFeedKind::ComingSoon,
                &country,
                "english",
                UPCOMING_WISHLIST_COUNT,
            ),
            client.store_releases(
                ReleaseFeedKind::EarlyAccessGraduations,
                &country,
                "english",
                EA_GRADUATIONS_COUNT,
            ),
        );

        let rate_limited = [&new_res, &pre_res, &wish_res, &ea_res].iter().any(|r| {
            r.as_ref()
                .is_err_and(|e| e.downcast_ref::<SteamError>() == Some(&SteamError::RateLimited))
        });

        let all_ok = new_res.is_ok() && pre_res.is_ok() && wish_res.is_ok() && ea_res.is_ok();
        let any_recent_ok = new_res.is_ok() || ea_res.is_ok();
        let any_upcoming_ok = pre_res.is_ok() || wish_res.is_ok() || ea_res.is_ok();

        let (merged_new, merged_soon) = merge_release_buckets(
            new_res.unwrap_or_default(),
            pre_res.unwrap_or_default(),
            wish_res.unwrap_or_default(),
            ea_res.unwrap_or_default(),
        );

        if all_ok {
            let payload = CachedReleases {
                schema_version: RELEASES_CACHE_VERSION,
                fetched_at: now,
                new_this_week: merged_new.clone(),
                coming_soon: merged_soon.clone(),
            };
            write_cached_releases(&country, &payload);
            return Ok(ReleasesSnapshot {
                new_this_week: merged_new,
                coming_soon: merged_soon,
                offline: false,
                rate_limited: false,
            });
        }

        let fallback = cached.unwrap_or_default();
        let new_this_week = if any_recent_ok && !merged_new.is_empty() {
            merged_new
        } else {
            fallback.new_this_week
        };
        let coming_soon = if any_upcoming_ok && !merged_soon.is_empty() {
            merged_soon
        } else {
            fallback.coming_soon
        };
        if new_this_week.is_empty() && coming_soon.is_empty() && !rate_limited {
            anyhow::bail!("failed to load Steam store releases");
        }
        Ok(ReleasesSnapshot {
            new_this_week,
            coming_soon,
            offline: false,
            rate_limited,
        })
    }
}

fn parse_extension_timestamp(raw: Option<&str>) -> u64 {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0;
    };
    if let Ok(num) = trimmed.parse::<u64>() {
        // Normalize JavaScript millisecond epochs (`Date.now()`) to seconds.
        return if num >= 100_000_000_000 {
            num / 1_000
        } else {
            num
        };
    }
    irori_core::util::parse_date_time(trimmed)
        .and_then(|ts| u64::try_from(ts).ok())
        .unwrap_or(0)
}

fn escape_html_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn feed_item_to_article(item: FeedItemRecord) -> FeedArticle {
    let source_name = item
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| item.ext_id.clone());
    let id = {
        let trimmed = item.id.trim();
        if trimmed.is_empty() {
            item.url.clone()
        } else {
            trimmed.to_owned()
        }
    };
    let summary = item.summary.unwrap_or_default();
    let body_html = if summary.is_empty() {
        String::new()
    } else {
        format!("<p>{}</p>", escape_html_text(&summary))
    };

    FeedArticle {
        id,
        source_id: format!("ext:{}", item.ext_id),
        source_name,
        title: item.title,
        url: item.url,
        published_at: parse_extension_timestamp(item.published_at.as_deref()),
        author: String::new(),
        summary,
        body_html,
        image_url: item.image_url,
    }
}

fn normalize_article_dedup_key(article: &FeedArticle) -> String {
    let raw_url = article.url.trim();
    if raw_url.is_empty() {
        return format!("id:{}", article.id.trim());
    }
    let without_fragment = raw_url
        .split_once('#')
        .map_or(raw_url, |(before, _)| before);
    let Some((scheme, rest)) = without_fragment.split_once("://") else {
        return without_fragment.to_ascii_lowercase();
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => (
            rest.get(..idx).unwrap_or(rest),
            rest.get(idx..).unwrap_or(""),
        ),
        None => (rest, ""),
    };
    let auth_lower = authority.to_ascii_lowercase();
    let normalized_auth = match scheme_lower.as_str() {
        "https" => auth_lower.strip_suffix(":443").unwrap_or(&auth_lower),
        "http" => auth_lower.strip_suffix(":80").unwrap_or(&auth_lower),
        _ => auth_lower.as_str(),
    };
    let (path, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };
    let trimmed_path = path.trim_end_matches('/');
    match query {
        Some(q) => format!("{scheme_lower}://{normalized_auth}{trimmed_path}?{q}"),
        None => format!("{scheme_lower}://{normalized_auth}{trimmed_path}"),
    }
}

fn merge_extension_feed_items(
    native_articles: Vec<FeedArticle>,
    ext_items: Vec<FeedItemRecord>,
) -> Vec<FeedArticle> {
    let mut ext_articles: Vec<FeedArticle> =
        ext_items.into_iter().map(feed_item_to_article).collect();
    irori_core::util::sort_by(&mut ext_articles, |a, b| {
        b.published_at
            .cmp(&a.published_at)
            .then_with(|| a.title.cmp(&b.title))
    });

    let mut seen = HashSet::with_capacity(native_articles.len() + ext_articles.len());
    let mut merged = Vec::with_capacity(native_articles.len() + ext_articles.len());

    // Native RSS/Atom articles take precedence when URLs match so richer RSS
    // metadata (author, full body_html) is preserved.
    for article in native_articles {
        if seen.insert(normalize_article_dedup_key(&article)) {
            merged.push(article);
        }
    }
    for article in ext_articles {
        if seen.insert(normalize_article_dedup_key(&article)) {
            merged.push(article);
        }
    }

    irori_core::util::sort_by(&mut merged, |a, b| {
        b.published_at
            .cmp(&a.published_at)
            .then_with(|| a.title.cmp(&b.title))
    });
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(
        appid: u32,
        name: &str,
        soon: bool,
        full_release: bool,
        reviews: Option<u32>,
    ) -> StoreReleaseItem {
        StoreReleaseItem {
            appid,
            name: name.into(),
            is_coming_soon: soon,
            is_full_release: full_release,
            review_count: reviews,
            ..Default::default()
        }
    }

    #[test]
    fn cache_freshness_rejects_old_schema_version() {
        let now = 1_796_000_000;
        let v1 = CachedReleases {
            schema_version: 0,
            fetched_at: now - 60,
            ..Default::default()
        };
        assert!(!is_releases_fresh(&v1, now));

        let v2 = CachedReleases {
            schema_version: RELEASES_CACHE_VERSION,
            fetched_at: now - 60,
            ..Default::default()
        };
        assert!(is_releases_fresh(&v2, now));

        let expired = CachedReleases {
            schema_version: RELEASES_CACHE_VERSION,
            fetched_at: now - RELEASES_TTL_SECS - 1,
            ..Default::default()
        };
        assert!(!is_releases_fresh(&expired, now));
    }

    #[test]
    fn merge_release_buckets_prioritizes_preorders_major_1_0_then_wishlisted() {
        let recent = vec![item(10, "Recent Hit", false, false, Some(500))];
        let preorders = vec![item(1, "Dawn of War IV", true, false, Some(301))];
        let wishlisted = vec![
            item(1, "Dawn of War IV", true, false, Some(301)), // dup of preorder
            item(2, "HUNGER", true, false, None),
        ];
        let ea = vec![
            item(3, "Path of Exile 2", true, true, Some(170_706)),
            item(4, "Smaller Indie 1.0", true, true, Some(250)),
            item(5, "Recent Major 1.0", false, true, Some(2_000)),
            item(6, "Recent Indie 1.0", false, true, Some(200)),
        ];

        let (new_this_week, coming_soon) = merge_release_buckets(recent, preorders, wishlisted, ea);

        assert_eq!(
            coming_soon.iter().map(|i| i.appid).collect::<Vec<_>>(),
            vec![1, 3, 2, 4]
        );
        assert_eq!(
            new_this_week.iter().map(|i| i.appid).collect::<Vec<_>>(),
            vec![5, 10, 6]
        );
    }

    #[test]
    fn converts_and_merges_extension_feed_items_sorted_and_deduplicated() {
        let native = vec![
            FeedArticle {
                id: "rps-1".into(),
                source_id: "rps".into(),
                source_name: "Rock Paper Shotgun".into(),
                title: "Native Older".into(),
                url: "https://www.rockpapershotgun.com/hades-patch/".into(),
                published_at: 1_764_200_000,
                author: "RPS Staff".into(),
                summary: "Native summary".into(),
                body_html: "<p>Full native RSS body</p>".into(),
                image_url: None,
            },
            FeedArticle {
                id: "gol-1".into(),
                source_id: "gamingonlinux".into(),
                source_name: "GamingOnLinux".into(),
                title: "Native Newest".into(),
                url: "https://www.gamingonlinux.com/proton-10".into(),
                published_at: 1_764_300_000,
                ..Default::default()
            },
        ];

        let ext_items = vec![
            // Duplicate of native RPS URL with uppercase host, :443, and fragment.
            FeedItemRecord {
                ext_id: "community.feeds".into(),
                id: "ext-dup".into(),
                title: "Duplicate Hades Patch".into(),
                url: "https://WWW.ROCKPAPERSHOTGUN.COM:443/hades-patch#comments".into(),
                source: Some("Community Wire".into()),
                summary: Some("Dup summary".into()),
                image_url: None,
                published_at: Some("1764200000".into()),
            },
            // Middle timestamp via RFC 3339, with HTML characters in summary.
            FeedItemRecord {
                ext_id: "community.feeds".into(),
                id: "ext-mid".into(),
                title: "Extension Middle Story".into(),
                url: "https://news.example.com/middle-story".into(),
                source: Some("Indie Radar".into()),
                summary: Some("Patch <script>alert(1)</script> & fixes".into()),
                image_url: Some("https://cdn.example.com/mid.png".into()),
                published_at: Some("2025-11-27T06:00:00Z".into()),
            },
            // Newest overall via JS millisecond timestamp, omitting source -> falls back to ext_id.
            FeedItemRecord {
                ext_id: "community.breaking".into(),
                id: "ext-top".into(),
                title: "Extension Breaking Story".into(),
                url: "https://news.example.com/breaking".into(),
                source: None,
                summary: Some("Just announced".into()),
                image_url: None,
                published_at: Some("1764400000000".into()),
            },
            // Duplicate of ext-mid URL with trailing slash (older timestamp).
            FeedItemRecord {
                ext_id: "community.other".into(),
                id: "ext-mid-dup".into(),
                title: "Older Mirror".into(),
                url: "https://news.example.com/middle-story/".into(),
                source: Some("Mirror".into()),
                summary: None,
                image_url: None,
                published_at: Some("2025-11-26".into()),
            },
        ];

        let merged = merge_extension_feed_items(native, ext_items);
        let titles: Vec<&str> = merged.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Extension Breaking Story",
                "Native Newest",
                "Extension Middle Story",
                "Native Older",
            ]
        );

        // Native article wins on URL collision, preserving author and body_html.
        let rps = merged.iter().find(|a| a.id == "rps-1").unwrap();
        assert_eq!(rps.author, "RPS Staff");
        assert_eq!(rps.body_html, "<p>Full native RSS body</p>");

        // Extension source fallback and HTML-escaped body_html.
        let breaking = &merged[0];
        assert_eq!(breaking.source_id, "ext:community.breaking");
        assert_eq!(breaking.source_name, "community.breaking");
        assert_eq!(breaking.published_at, 1_764_400_000);

        let middle = &merged[2];
        assert_eq!(middle.source_id, "ext:community.feeds");
        assert_eq!(middle.source_name, "Indie Radar");
        assert_eq!(
            middle.image_url.as_deref(),
            Some("https://cdn.example.com/mid.png")
        );
        assert_eq!(
            middle.body_html,
            "<p>Patch &lt;script&gt;alert(1)&lt;/script&gt; &amp; fixes</p>"
        );
    }

    #[test]
    fn dedup_falls_back_to_id_when_url_is_empty() {
        let native = vec![FeedArticle {
            id: "shared-id".into(),
            title: "Native".into(),
            published_at: 10,
            ..Default::default()
        }];
        let ext = vec![FeedItemRecord {
            ext_id: "community.feed".into(),
            id: "shared-id".into(),
            title: "Ext".into(),
            url: String::new(),
            published_at: Some("20".into()),
            ..Default::default()
        }];
        let merged = merge_extension_feed_items(native, ext);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].title, "Native");
    }
}
