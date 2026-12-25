//! Backend facade for Gaming news RSS/Atom feeds, Reader Mode, and keyless
//! Steam weekly releases. Respects offline mode and never polls in the background.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use irori_core::{Event, Paths, json_store};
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
        let result = crate::news_progressive::fetch_feeds_with_preview(&cfg, force, preview).await;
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
}
