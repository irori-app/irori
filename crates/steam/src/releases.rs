//! Keyless Steam new releases and popular upcoming games via
//! `IStoreQueryService/Query/v1`. Requires no API key or Steam sign-in.

mod genres;

use genres::release_genres;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::Client;
use crate::library::lenient_u64;

/// Maximum store items requested per release bucket.
pub const MAX_RELEASES_COUNT: u32 = 80;
/// Days before `now` retained in the recent releases window.
pub const RECENT_WINDOW_DAYS: u64 = 7;
/// Days after `now` retained in the upcoming releases window.
pub const UPCOMING_WINDOW_DAYS: u64 = 30;
/// Minimum Steam review count required for an Early Access -> 1.0 graduation
/// to appear in the calendar, filtering out low-signal titles.
pub const MIN_EA_GRADUATION_REVIEWS: u32 = 150;
/// Review threshold above which an Early Access -> 1.0 graduation is treated
/// as a headline release alongside top pre-orders.
pub const MAJOR_EA_GRADUATION_REVIEWS: u32 = 1_000;
const SECS_PER_DAY: u64 = 86_400;
/// Exclude Adult Only Sexual Content (3) and Frequent Nudity or Sexual Content (4)
/// while keeping descriptor 1 ("Some Nudity or Sexual Content") so mainstream
/// M-rated releases like Path of Exile 2 or Attack on Titan 3 are not dropped.
const EXCLUDED_CONTENT_DESCRIPTORS: [u32; 2] = [3, 4];

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// True when `item` has a concrete release date within `now - 7d ..= now + 30d`
/// and is not an undated or vague TBA/year-only placeholder.
pub fn is_within_release_window(item: &StoreReleaseItem, now_ts: u64) -> bool {
    let Some(ts) = item.release_date else {
        return false;
    };
    let min_ts = now_ts.saturating_sub(RECENT_WINDOW_DAYS * SECS_PER_DAY);
    let max_ts = now_ts.saturating_add(UPCOMING_WINDOW_DAYS * SECS_PER_DAY);
    if ts < min_ts || ts > max_ts {
        return false;
    }
    if item.is_coming_soon
        && let Some(label) = item.release_label.as_deref()
        && is_vague_release_label(label)
    {
        return false;
    }
    true
}

fn is_vague_release_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if matches!(
        lower.as_str(),
        "to be announced" | "tba" | "tbd" | "coming soon" | "planned"
    ) || lower.contains("to be announced")
        || lower.starts_with("q1 ")
        || lower.starts_with("q2 ")
        || lower.starts_with("q3 ")
        || lower.starts_with("q4 ")
    {
        return true;
    }
    lower.len() == 4 && lower.bytes().all(|b| b.is_ascii_digit())
}

/// Keep only items with concrete release dates in `now - 7d ..= now + 30d`.
pub fn filter_release_window(items: Vec<StoreReleaseItem>, now_ts: u64) -> Vec<StoreReleaseItem> {
    items
        .into_iter()
        .filter(|item| is_within_release_window(item, now_ts))
        .collect()
}

/// Which Steam store release bucket to query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseFeedKind {
    /// Recently released top sellers (`sort = 10`, `released_only = true`,
    /// server-side `release_date_type = 1` over `now - 7d ..= now`).
    NewThisWeek,
    /// Most wishlisted upcoming games (`sort = 23`, `coming_soon_only = true`,
    /// server-side `release_date_type = 1` over `now ..= now + 30d`).
    ComingSoon,
    /// Top-selling upcoming pre-orders (`sort = 13`, `coming_soon_only = true`,
    /// server-side `release_date_type = 1` over `now ..= now + 30d`), filtered
    /// to items with a purchase option so Steam's unranked unpriced tail is dropped.
    ComingSoonPreorders,
    /// Games graduating from Early Access to 1.0 (`sort = 23`,
    /// server-side `release_date_type = 3` over `now - 7d ..= now + 30d`),
    /// using `release_from_early_access_date` and filtering low-review titles.
    EarlyAccessGraduations,
}

/// One game entry returned by Steam's store query for weekly releases.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreReleaseItem {
    pub appid: u32,
    pub name: String,
    pub short_description: String,
    pub store_url: String,
    pub header_image: Option<String>,
    /// Panoramic library artwork when returned in the same assets record.
    pub hero_image: Option<String>,
    pub release_date: Option<u64>,
    pub release_label: Option<String>,
    pub is_coming_soon: bool,
    pub is_full_release: bool,
    pub is_free: bool,
    pub price_formatted: Option<String>,
    pub discount_pct: Option<i32>,
    pub review_count: Option<u32>,
    pub windows: bool,
    pub linux: bool,
    pub macos: bool,
    pub developer: String,
    pub genres: Vec<String>,
    pub demo_appid: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct QueryEnvelope {
    response: QueryResponse,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct QueryResponse {
    store_items: Vec<RawStoreItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawStoreItem {
    #[serde(deserialize_with = "lenient_u64")]
    appid: u64,
    #[serde(deserialize_with = "lenient_u64")]
    id: u64,
    name: String,
    store_url_path: String,
    is_free: Option<bool>,
    tagids: Vec<u32>,
    basic_info: RawBasicInfo,
    assets: RawAssets,
    release: RawRelease,
    platforms: RawPlatforms,
    reviews: RawReviews,
    best_purchase_option: Option<RawPurchaseOption>,
    related_items: RawRelatedItems,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawRelatedItems {
    #[serde(deserialize_with = "lenient_demo_appid")]
    demo_appid: Option<u32>,
}

fn lenient_demo_appid<'de, D>(deserializer: D) -> std::result::Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    let parse_one = |v: &serde_json::Value| -> Option<u32> {
        let n = v
            .as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))?;
        u32::try_from(n).ok().filter(|&id| id > 0)
    };
    Ok(match &val {
        serde_json::Value::Array(arr) => arr.iter().find_map(parse_one),
        _ => parse_one(&val),
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawBasicInfo {
    short_description: String,
    developers: Vec<RawNamed>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawNamed {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawAssets {
    asset_url_format: String,
    header: String,
    main_capsule: String,
    library_hero: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawRelease {
    #[serde(deserialize_with = "lenient_u64")]
    steam_release_date: u64,
    #[serde(deserialize_with = "lenient_u64")]
    release_from_early_access_date: u64,
    is_coming_soon: bool,
    custom_release_date_message: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawReviews {
    summary_filtered: Option<RawReviewSummary>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawReviewSummary {
    #[serde(deserialize_with = "lenient_u64")]
    review_count: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawPlatforms {
    windows: bool,
    steamos_linux: bool,
    mac: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawPurchaseOption {
    formatted_final_price: String,
    discount_pct: Option<i32>,
}

fn resolve_asset_url(assets_base: &str, assets: &RawAssets) -> Option<String> {
    let file = if !assets.header.is_empty() {
        assets.header.as_str()
    } else if !assets.main_capsule.is_empty() {
        assets.main_capsule.as_str()
    } else {
        return None;
    };
    asset_url(assets_base, assets, file)
}

fn asset_url(assets_base: &str, assets: &RawAssets, file: &str) -> Option<String> {
    if file.trim().is_empty() || assets.asset_url_format.is_empty() {
        return None;
    }
    let rel = assets.asset_url_format.replace("${FILENAME}", file);
    let base = assets_base.trim_end_matches('/');
    let rel = rel.trim_start_matches('/');
    Some(format!("{base}/{rel}"))
}

impl Client {
    /// Fetch keyless weekly Steam releases, most wishlisted upcoming games,
    /// top upcoming pre-orders, or Early Access -> 1.0 graduations.
    pub async fn store_releases(
        &self,
        kind: ReleaseFeedKind,
        country: &str,
        language: &str,
        count: u32,
    ) -> Result<Vec<StoreReleaseItem>> {
        let count = count.clamp(1, MAX_RELEASES_COUNT);
        let cc = if country.trim().len() == 2 {
            country.trim().to_ascii_uppercase()
        } else {
            "US".to_string()
        };
        let lang = if language.trim().is_empty() {
            "english"
        } else {
            language.trim()
        };
        let now_ts = now_unix();
        let recent_start = now_ts.saturating_sub(RECENT_WINDOW_DAYS * SECS_PER_DAY);
        let upcoming_end = now_ts.saturating_add(UPCOMING_WINDOW_DAYS * SECS_PER_DAY);

        let (sort, filters) = match kind {
            ReleaseFeedKind::NewThisWeek => (
                10,
                json!({
                    "released_only": true,
                    "type_filters": { "include_games": true },
                    "content_descriptors_excluded": EXCLUDED_CONTENT_DESCRIPTORS,
                    "release_date_filter": {
                        "release_date_type": 1,
                        "start_date": recent_start,
                        "end_date": now_ts,
                    },
                }),
            ),
            ReleaseFeedKind::ComingSoon => (
                23,
                json!({
                    "coming_soon_only": true,
                    "type_filters": { "include_games": true },
                    "content_descriptors_excluded": EXCLUDED_CONTENT_DESCRIPTORS,
                    "release_date_filter": {
                        "release_date_type": 1,
                        "start_date": now_ts,
                        "end_date": upcoming_end,
                    },
                }),
            ),
            ReleaseFeedKind::ComingSoonPreorders => (
                13,
                json!({
                    "coming_soon_only": true,
                    "type_filters": { "include_games": true },
                    "content_descriptors_excluded": EXCLUDED_CONTENT_DESCRIPTORS,
                    "release_date_filter": {
                        "release_date_type": 1,
                        "start_date": now_ts,
                        "end_date": upcoming_end,
                    },
                }),
            ),
            ReleaseFeedKind::EarlyAccessGraduations => (
                23,
                json!({
                    "type_filters": { "include_games": true },
                    "content_descriptors_excluded": EXCLUDED_CONTENT_DESCRIPTORS,
                    "release_date_filter": {
                        "release_date_type": 3,
                        "start_date": recent_start,
                        "end_date": upcoming_end,
                    },
                }),
            ),
        };
        let payload = json!({
            "query": {
                "start": 0,
                "count": count,
                "sort": sort,
                "filters": filters,
            },
            "context": {
                "language": lang,
                "country_code": cc,
                "steam_realm": 1,
            },
            "data_request": {
                "include_assets": true,
                "include_release": true,
                "include_platforms": true,
                "include_basic_info": true,
                "include_reviews": true,
                "include_related_items": true,
                "include_tag_count": 6,
            },
        });
        let url = format!("{}/IStoreQueryService/Query/v1/", self.endpoints().api);
        let query = [("input_json", payload.to_string())];
        let env: QueryEnvelope = self.get_json(url, &query, "Steam store releases").await?;
        let store_base = self.endpoints().store.trim_end_matches('/');
        let assets_base = self.endpoints().assets.as_str();

        let items: Vec<StoreReleaseItem> = env
            .response
            .store_items
            .into_iter()
            .filter_map(|raw| {
                let appid_u64 = if raw.appid > 0 { raw.appid } else { raw.id };
                let appid = u32::try_from(appid_u64).ok().filter(|&n| n > 0)?;
                let name = raw.name.trim().to_string();
                if name.is_empty() {
                    return None;
                }
                let price_formatted = raw
                    .best_purchase_option
                    .as_ref()
                    .map(|p| p.formatted_final_price.trim().to_string())
                    .filter(|s| !s.is_empty());
                if kind == ReleaseFeedKind::ComingSoonPreorders && price_formatted.is_none() {
                    return None;
                }
                let review_count = raw
                    .reviews
                    .summary_filtered
                    .as_ref()
                    .and_then(|s| u32::try_from(s.review_count).ok())
                    .filter(|&n| n > 0);
                let (release_date, is_coming_soon, is_full_release) =
                    if kind == ReleaseFeedKind::EarlyAccessGraduations {
                        let ea_ts = raw.release.release_from_early_access_date;
                        if ea_ts == 0 || review_count.unwrap_or(0) < MIN_EA_GRADUATION_REVIEWS {
                            return None;
                        }
                        (Some(ea_ts), ea_ts > now_ts, true)
                    } else {
                        (
                            (raw.release.steam_release_date > 0)
                                .then_some(raw.release.steam_release_date),
                            raw.release.is_coming_soon,
                            false,
                        )
                    };
                let store_url = if !raw.store_url_path.trim().is_empty() {
                    format!(
                        "{store_base}/{}",
                        raw.store_url_path.trim_start_matches('/')
                    )
                } else {
                    format!("{store_base}/app/{appid}/")
                };
                let genres = release_genres(raw.tagids);
                let discount_pct = raw
                    .best_purchase_option
                    .as_ref()
                    .and_then(|p| p.discount_pct)
                    .filter(|&pct| pct > 0);
                let release_label =
                    Some(raw.release.custom_release_date_message.trim().to_string())
                        .filter(|s| !s.is_empty());
                let developer = raw
                    .basic_info
                    .developers
                    .into_iter()
                    .next()
                    .map(|d| d.name)
                    .unwrap_or_default();

                Some(StoreReleaseItem {
                    appid,
                    name,
                    short_description: raw.basic_info.short_description.trim().to_string(),
                    store_url,
                    header_image: resolve_asset_url(assets_base, &raw.assets),
                    hero_image: asset_url(assets_base, &raw.assets, &raw.assets.library_hero),
                    release_date,
                    release_label,
                    is_coming_soon,
                    is_full_release,
                    is_free: raw.is_free.unwrap_or(false),
                    price_formatted,
                    discount_pct,
                    review_count,
                    windows: raw.platforms.windows,
                    linux: raw.platforms.steamos_linux,
                    macos: raw.platforms.mac,
                    developer,
                    genres,
                    demo_appid: raw.related_items.demo_appid,
                })
            })
            .collect();
        Ok(filter_release_window(items, now_ts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SteamError;
    use crate::api::Endpoints;
    use irori_depot::test_server::{Resp, TestServer};

    #[test]
    fn release_assets_keep_panoramas_separate_from_capsules() {
        let art:RawAssets = serde_json::from_str(r#"{"asset_url_format":"apps/7/${FILENAME}?v=2","main_capsule":"capsule.jpg","library_hero":"hero.jpg"}"#).unwrap();
        let base = "https://cdn.example.com";
        assert_eq!(
            resolve_asset_url(base, &art).as_deref(),
            Some("https://cdn.example.com/apps/7/capsule.jpg?v=2")
        );
        assert_eq!(
            asset_url(base, &art, &art.library_hero).as_deref(),
            Some("https://cdn.example.com/apps/7/hero.jpg?v=2")
        );
        let old: StoreReleaseItem =
            serde_json::from_str(r#"{"appid":7,"header_image":"header"}"#).unwrap();
        assert!(old.hero_image.is_none());
        assert!(asset_url(base, &art, "").is_none());
    }

    #[test]
    fn release_window_filters_old_far_future_and_tba_entries() {
        let now = 1_795_000_000_u64;
        let item =
            |appid: u32, date: Option<u64>, soon: bool, label: Option<&str>| StoreReleaseItem {
                appid,
                name: format!("Game {appid}"),
                release_date: date,
                is_coming_soon: soon,
                release_label: label.map(str::to_string),
                ..Default::default()
            };

        // Recent (2 days ago) and upcoming (12 days ahead) pass.
        assert!(is_within_release_window(
            &item(1, Some(now - 2 * SECS_PER_DAY), false, None),
            now
        ));
        assert!(is_within_release_window(
            &item(2, Some(now + 12 * SECS_PER_DAY), true, None),
            now
        ));
        // Exact boundaries pass.
        assert!(is_within_release_window(
            &item(
                3,
                Some(now - RECENT_WINDOW_DAYS * SECS_PER_DAY),
                false,
                None
            ),
            now
        ));
        assert!(is_within_release_window(
            &item(
                4,
                Some(now + UPCOMING_WINDOW_DAYS * SECS_PER_DAY),
                true,
                None
            ),
            now
        ));

        // 2019 RDR2, 2024 Bodycam, 8 days ago, 31 days ahead, TBA, and undated fail.
        assert!(!is_within_release_window(
            &item(1174180, Some(1_575_504_000), false, None),
            now
        ));
        assert!(!is_within_release_window(
            &item(2406770, Some(1_717_718_400), false, None),
            now
        ));
        assert!(!is_within_release_window(
            &item(5, Some(now - 8 * SECS_PER_DAY), false, None),
            now
        ));
        assert!(!is_within_release_window(
            &item(6, Some(now + 31 * SECS_PER_DAY), true, None),
            now
        ));
        assert!(!is_within_release_window(
            &item(7, None, true, Some("To be announced")),
            now
        ));
        assert!(!is_within_release_window(
            &item(
                8,
                Some(now + 10 * SECS_PER_DAY),
                true,
                Some("To be announced")
            ),
            now
        ));
        assert!(!is_within_release_window(
            &item(9, Some(now + 10 * SECS_PER_DAY), true, Some("2027")),
            now
        ));
    }

    #[tokio::test]
    async fn fetches_all_release_buckets_and_applies_filters() {
        let now = now_unix();
        let recent_ts = now.saturating_sub(2 * SECS_PER_DAY);
        let upcoming_ts = now.saturating_add(10 * SECS_PER_DAY);
        let ea_grad_ts = now.saturating_add(11 * SECS_PER_DAY);
        let server = TestServer::start(move |req| {
            // Every bucket must exclude only [3, 4] (never descriptor 1) and include a release_date_filter.
            let has_valid_descriptors =
                req.path.contains("%5B3%2C4%5D") || req.path.contains("[3,4]");
            let has_date_filter = req.path.contains("release_date_filter");
            if req.path.contains("ZZ") {
                return Resp::status(429);
            }
            if !has_valid_descriptors || !has_date_filter {
                return Resp::status(400);
            }

            if req.path.contains("sort%22%3A10") || req.path.contains("\"sort\":10") {
                Resp::json(json!({
                    "response": {
                        "store_items": [
                            {
                                "appid": 1799840,
                                "name": "Queen's Domain",
                                "store_url_path": "app/1799840/Queens_Domain",
                                "tagids": [4231, 492, 19],
                                "basic_info": {
                                    "short_description": "Retro-fantasy action RPG.",
                                    "developers": [{"name": "Freshly Baked Games"}]
                                },
                                "assets": {
                                    "asset_url_format": "steam/apps/1799840/${FILENAME}?t=123",
                                    "library_hero": "hero.jpg",
                                    "header": "abc/header.jpg"
                                },
                                "release": { "steam_release_date": recent_ts },
                                "platforms": { "windows": true, "steamos_linux": true, "mac": false },
                                "reviews": { "summary_filtered": { "review_count": 14349 } },
                                "best_purchase_option": {
                                    "formatted_final_price": "$19.99",
                                    "discount_pct": 10
                                }
                            },
                            {
                                "appid": 1174180,
                                "name": "Red Dead Redemption 2",
                                "release": { "steam_release_date": 1575504000 },
                                "platforms": { "windows": true }
                            }
                        ]
                    }
                }))
            } else if req.path.contains("sort%22%3A13") || req.path.contains("\"sort\":13") {
                Resp::json(json!({
                    "response": {
                        "store_items": [
                            {
                                "appid": 3384600,
                                "name": "Professor Layton and the New World of Steam",
                                "release": { "steam_release_date": upcoming_ts, "is_coming_soon": true },
                                "platforms": { "windows": true },
                                "best_purchase_option": { "formatted_final_price": "$59.99" }
                            },
                            {
                                "appid": 9999991,
                                "name": "Unpriced Tail Entry",
                                "release": { "steam_release_date": upcoming_ts, "is_coming_soon": true },
                                "platforms": { "windows": true }
                            }
                        ]
                    }
                }))
            } else if req.path.contains("release_date_type%22%3A3")
                || req.path.contains("\"release_date_type\":3")
            {
                Resp::json(json!({
                    "response": {
                        "store_items": [
                            {
                                "appid": 2694490,
                                "name": "Path of Exile 2",
                                "tagids": [4231, 122],
                                "release": {
                                    "steam_release_date": 1733510040,
                                    "release_from_early_access_date": ea_grad_ts,
                                    "is_coming_soon": false
                                },
                                "reviews": { "summary_filtered": { "review_count": 170706 } },
                                "platforms": { "windows": true }
                            },
                            {
                                "appid": 9999992,
                                "name": "Tiny EA Flip",
                                "release": {
                                    "steam_release_date": 1733510040,
                                    "release_from_early_access_date": ea_grad_ts
                                },
                                "reviews": { "summary_filtered": { "review_count": 12 } },
                                "platforms": { "windows": true }
                            }
                        ]
                    }
                }))
            } else {
                Resp::json(json!({
                    "response": {
                        "store_items": [
                            {
                                "appid": 2999000,
                                "name": "Starlight Odyssey",
                                "tagids": [1663, 3859],
                                "release": {
                                    "steam_release_date": upcoming_ts,
                                    "is_coming_soon": true
                                },
                                "platforms": { "windows": true }
                            },
                            {
                                "appid": 1422450,
                                "name": "Deadlock",
                                "tagids": [1663, 3859],
                                "release": {
                                    "is_coming_soon": true,
                                    "custom_release_date_message": "To be announced"
                                },
                                "platforms": { "windows": true }
                            }
                        ]
                    }
                }))
            }
        });
        let api = Client::with_endpoints(Endpoints {
            api: server.base(),
            store: "https://store.steampowered.com".into(),
            login: server.base(),
            assets: "https://cdn.example.com".into(),
        })
        .unwrap();

        let new_games = api
            .store_releases(ReleaseFeedKind::NewThisWeek, "US", "english", 10)
            .await
            .unwrap();
        assert_eq!(new_games.len(), 1);
        assert_eq!(new_games[0].appid, 1799840);
        assert_eq!(
            new_games[0].header_image.as_deref(),
            Some("https://cdn.example.com/steam/apps/1799840/abc/header.jpg?t=123")
        );
        assert_eq!(
            new_games[0].hero_image.as_deref(),
            Some("https://cdn.example.com/steam/apps/1799840/hero.jpg?t=123")
        );
        assert_eq!(new_games[0].price_formatted.as_deref(), Some("$19.99"));
        assert_eq!(new_games[0].discount_pct, Some(10));
        assert_eq!(new_games[0].review_count, Some(14349));
        assert!(!new_games[0].is_full_release);
        assert!(new_games[0].windows && new_games[0].linux && !new_games[0].macos);
        assert_eq!(new_games[0].genres, vec!["Action RPG", "Indie", "Action"]);

        let soon = api
            .store_releases(ReleaseFeedKind::ComingSoon, "US", "english", 10)
            .await
            .unwrap();
        assert_eq!(soon.len(), 1);
        assert_eq!(soon[0].appid, 2999000);
        assert!(soon[0].is_coming_soon);
        assert!(!soon[0].is_full_release);

        let preorders = api
            .store_releases(ReleaseFeedKind::ComingSoonPreorders, "US", "english", 10)
            .await
            .unwrap();
        assert_eq!(preorders.len(), 1);
        assert_eq!(preorders[0].appid, 3384600);
        assert_eq!(preorders[0].price_formatted.as_deref(), Some("$59.99"));

        let grads = api
            .store_releases(ReleaseFeedKind::EarlyAccessGraduations, "US", "english", 10)
            .await
            .unwrap();
        assert_eq!(grads.len(), 1);
        assert_eq!(grads[0].appid, 2694490);
        assert_eq!(grads[0].release_date, Some(ea_grad_ts));
        assert!(grads[0].is_full_release);
        assert!(grads[0].is_coming_soon);
        assert_eq!(grads[0].review_count, Some(170706));

        let err = api
            .store_releases(ReleaseFeedKind::ComingSoon, "ZZ", "english", 10)
            .await
            .unwrap_err();
        assert_eq!(
            err.downcast_ref::<SteamError>(),
            Some(&SteamError::RateLimited)
        );
    }

    #[test]
    fn parses_demo_appid_array_scalar_and_zero() {
        let arr: RawRelatedItems = serde_json::from_str(r#"{"demo_appid":[234567]}"#).unwrap();
        assert_eq!(arr.demo_appid, Some(234_567));
        let scalar: RawRelatedItems = serde_json::from_str(r#"{"demo_appid":987654}"#).unwrap();
        assert_eq!(scalar.demo_appid, Some(987_654));
        let zero: RawRelatedItems = serde_json::from_str(r#"{"demo_appid":[0]}"#).unwrap();
        assert_eq!(zero.demo_appid, None);
    }
}
