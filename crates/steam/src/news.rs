//! Official game news and patch notes from Steam's public
//! `ISteamNews/GetNewsForApp/v2` endpoint. Needs no key or Steam sign-in.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::api::Client;
use crate::library::lenient_u64;

/// Maximum announcements requested for one app in a single call.
pub const MAX_NEWS_COUNT: u32 = 50;

/// Coarse category of a Steam announcement item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewsKind {
    PatchNotes,
    #[default]
    News,
    Promo,
}

impl NewsKind {
    /// True for promotional, sale, award-voting, bundle, or marketing posts.
    pub fn is_promo(self) -> bool {
        matches!(self, Self::Promo)
    }
}

/// Visual badge tier derived from a Steam announcement's [`NewsKind`], title,
/// and tags without altering coarse filter semantics (`PatchNotes`/`News`/`Promo`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NewsBadge {
    PatchNotes,
    Update,
    DevBlog,
    #[default]
    News,
    Promo,
}

/// Derive a richer display badge (`Patch notes`, `Update`, `Dev blog`, `News`,
/// or `Promo`) while keeping [`NewsKind`] backward-compatible for filters.
pub fn classify_badge(kind: NewsKind, title: &str, tags: &[String]) -> NewsBadge {
    let lower = title.to_ascii_lowercase();
    match kind {
        NewsKind::Promo => NewsBadge::Promo,
        NewsKind::PatchNotes => {
            let explicit_notes = tags.iter().any(|t| {
                t.eq_ignore_ascii_case("patchnotes") || t.eq_ignore_ascii_case("patch_notes")
            }) || [
                "hotfix",
                "changelog",
                "bugfix",
                "bug fix",
                "patch notes",
                "release notes",
                "update notes",
            ]
            .iter()
            .any(|kw| lower.contains(kw));
            let major_update = !explicit_notes
                && [
                    "major update",
                    "content update",
                    "expansion",
                    "season ",
                    "now live",
                    " live!",
                    "is live",
                    "is out now",
                    "update ",
                    "patch ",
                ]
                .iter()
                .any(|kw| lower.contains(kw));
            if major_update {
                NewsBadge::Update
            } else {
                NewsBadge::PatchNotes
            }
        }
        NewsKind::News => {
            let dev_blog = [
                "dev blog",
                "devblog",
                "devlog",
                "dev diary",
                "developer diary",
                "development update",
                "roadmap",
                "behind the scenes",
                "what's coming",
                "whats coming",
                "coming in the next",
                "state of the game",
            ]
            .iter()
            .any(|kw| lower.contains(kw));
            if dev_blog {
                NewsBadge::DevBlog
            } else {
                NewsBadge::News
            }
        }
    }
}

/// One news item or patch note returned by Steam for an app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamNewsItem {
    pub gid: String,
    pub title: String,
    pub url: String,
    pub is_external_url: bool,
    pub author: String,
    pub contents: String,
    pub feedlabel: String,
    pub date: u64,
    pub feedname: String,
    pub appid: u32,
    pub tags: Vec<String>,
    pub kind: NewsKind,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawItem {
    gid: String,
    title: String,
    url: String,
    is_external_url: bool,
    author: String,
    contents: String,
    feedlabel: String,
    #[serde(deserialize_with = "lenient_u64")]
    date: u64,
    feedname: String,
    #[serde(deserialize_with = "lenient_u64")]
    appid: u64,
    tags: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawAppNews {
    newsitems: Vec<RawItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawEnvelope {
    appnews: RawAppNews,
}

/// Classify a Steam announcement into patch notes, promotional marketing, or
/// general developer news.
pub fn classify_kind(title: &str, tags: &[String]) -> NewsKind {
    if tags
        .iter()
        .any(|t| t.eq_ignore_ascii_case("patchnotes") || t.eq_ignore_ascii_case("patch_notes"))
    {
        return NewsKind::PatchNotes;
    }
    let lower = title.to_ascii_lowercase();
    let patch_word = [
        "patch",
        "hotfix",
        "changelog",
        "bugfix",
        "bug fix",
        "release notes",
        "update notes",
        "calibration",
        "maintenance update",
        "balance update",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if patch_word || has_version_token(&lower) {
        return NewsKind::PatchNotes;
    }
    if is_promo_tag(tags) || is_promo_title(&lower) {
        NewsKind::Promo
    } else {
        NewsKind::News
    }
}

fn is_promo_tag(tags: &[String]) -> bool {
    tags.iter().any(|tag| {
        let t = tag.to_ascii_lowercase();
        matches!(
            t.as_str(),
            "sale"
                | "sales"
                | "discount"
                | "promo"
                | "promotion"
                | "store_sale"
                | "steam_award_nomination_request"
                | "steam_award_vote_request"
                | "steam_awards"
                | "steamawards"
                | "steam_game_festival_broadcast"
                | "free_weekend"
                | "merch"
                | "merchandise"
                | "giveaway"
        ) || t.contains("steam_award")
            || t.contains("vote_request")
            || t.contains("nomination_request")
    })
}

fn is_promo_title(lower: &str) -> bool {
    const PROMO_PHRASES: &[&str] = &[
        // Sales and discounts
        "% off",
        "on sale",
        "sale!",
        "sale now",
        "sale is",
        "sale starts",
        "sale ends",
        "steam sale",
        "autumn sale",
        "winter sale",
        "summer sale",
        "spring sale",
        "holiday sale",
        "weekend sale",
        "midweek sale",
        "publisher sale",
        "franchise sale",
        "lunar new year sale",
        "festival sale",
        "anniversary sale",
        "celebration sale",
        "flash sale",
        "midweek madness",
        "midweek deal",
        "daily deal",
        "weekend deal",
        "weeklong deal",
        "black friday",
        "cyber monday",
        "save up to",
        "special offer",
        "limited-time offer",
        "limited time offer",
        "lowest price",
        "historical low",
        "biggest discount",
        "special discount",
        // Demo fests and free weekends
        "next fest",
        "demo fest",
        "free weekend",
        "play for free this weekend",
        "free to play this weekend",
        // Editions, bundles, merch, and upsells
        "deluxe edition",
        "collector's edition",
        "collectors edition",
        "ultimate edition",
        "humble bundle",
        "fanatical bundle",
        "soundtrack bundle",
        "complete bundle",
        "franchise bundle",
        "deluxe bundle",
        "collector's bundle",
        "special bundle",
        "crossover bundle",
        "new bundle",
        "bundle now",
        "bundle available",
        "bundle is",
        "bundle sale",
        "bundle!",
        "in a bundle",
        "merchandise",
        "plushie",
        "makeship",
        "youtooz",
        "fangamer",
        "pre-order",
        "preorder",
        "pre order",
        "buy now",
        "grab it now",
        // Award nominations and voting
        "steam awards",
        "nominate us",
        "nominate ",
        "vote for us",
        "vote for ",
        "golden joystick",
        "game awards",
        "labor of love",
        "sit back and relax award",
        // Wishlists and giveaways
        "wishlist now",
        "add to your wishlist",
        "add to wishlist",
        "wishlist our",
        "wishlist the",
        "to your wishlist",
        "giveaway",
        "win a key",
        "win a copy",
    ];
    PROMO_PHRASES.iter().any(|kw| lower.contains(kw)) || has_percent_discount(lower)
}

/// True when `lower` pairs a discount verb (`save`, `discount`, `off`) with a
/// percentage token like `40%`.
fn has_percent_discount(lower: &str) -> bool {
    let has_percent = lower.split_whitespace().any(|raw| {
        let tok = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '%');
        tok.strip_suffix('%')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
    });
    has_percent
        && (lower.contains("save ")
            || lower.contains("discount")
            || lower.contains(" off")
            || lower.contains("sale"))
}

/// True when `lower` contains a version token such as `v1.4`, `1.6.16`, or `update 2.1`.
fn has_version_token(lower: &str) -> bool {
    lower.split_whitespace().any(|raw| {
        let tok = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        let rest = tok.strip_prefix('v').unwrap_or(tok);
        let mut parts = rest.split('.');
        let Some(major) = parts.next() else {
            return false;
        };
        let Some(minor) = parts.next() else {
            return false;
        };
        if major.is_empty()
            || minor.is_empty()
            || !major.bytes().all(|b| b.is_ascii_digit())
            || !minor.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        // Require either a leading `v` (`v1.2`) or a third component (`1.6.16`)
        // so dates or decimals in prose ("2.5 million") stay News.
        tok.starts_with('v')
            || parts
                .next()
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl Client {
    /// Fetch official developer announcements and patch notes for `appid`.
    ///
    /// Uses `feeds=steam_community_announcements` so the feed stays focused on
    /// first-party developer posts rather than third-party press syndication.
    /// Unknown or unlisted apps (HTTP 403/404) return an empty list; HTTP 429
    /// surfaces [`crate::SteamError::RateLimited`].
    pub async fn app_news(
        &self,
        appid: u32,
        count: u32,
        max_length: u32,
    ) -> Result<Vec<SteamNewsItem>> {
        let count = count.clamp(1, MAX_NEWS_COUNT);
        let url = format!("{}/ISteamNews/GetNewsForApp/v2/", self.endpoints().api);
        let query = [
            ("appid", appid.to_string()),
            ("count", count.to_string()),
            ("maxlength", max_length.to_string()),
            ("feeds", "steam_community_announcements".to_string()),
        ];
        let answer: Option<RawEnvelope> = self
            .get_json_allowing(url, &query, "the game's news", &[403, 404])
            .await?;
        let Some(env) = answer else {
            return Ok(Vec::new());
        };
        let mut items: Vec<SteamNewsItem> = env
            .appnews
            .newsitems
            .into_iter()
            .filter(|raw| !raw.gid.is_empty() && !raw.title.trim().is_empty())
            .map(|raw| {
                let kind = classify_kind(&raw.title, &raw.tags);
                let item_app = u32::try_from(raw.appid).unwrap_or(appid);
                SteamNewsItem {
                    gid: raw.gid,
                    title: raw.title,
                    url: raw.url,
                    is_external_url: raw.is_external_url,
                    author: raw.author,
                    contents: raw.contents,
                    feedlabel: raw.feedlabel,
                    date: raw.date,
                    feedname: raw.feedname,
                    appid: if item_app == 0 { appid } else { item_app },
                    tags: raw.tags,
                    kind,
                }
            })
            .collect();
        items.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.gid.cmp(&a.gid)));
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SteamError;
    use crate::api::Endpoints;
    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;

    #[test]
    fn classifies_patch_notes_promos_and_general_news() {
        assert_eq!(
            classify_kind("Something new", &["patchnotes".into()]),
            NewsKind::PatchNotes
        );
        assert_eq!(
            classify_kind("Hotfix #31: Cross-Play fixes", &[]),
            NewsKind::PatchNotes
        );
        assert_eq!(
            classify_kind("Hotfix #32 + Steam Autumn Sale", &[]),
            NewsKind::PatchNotes
        );
        assert_eq!(
            classify_kind("Stardew Valley 1.6.16", &[]),
            NewsKind::PatchNotes
        );
        assert_eq!(
            classify_kind("Release v2.0 is live", &[]),
            NewsKind::PatchNotes
        );
        assert_eq!(
            classify_kind("Celebrating 2.5 million players!", &[]),
            NewsKind::News
        );
        assert_eq!(
            classify_kind("Developer Diary: Designing Act 3", &["mod_reviewed".into()]),
            NewsKind::News
        );
        assert_eq!(
            classify_kind("New Hades II Merchandise!", &["mod_reviewed".into()]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind(
                "Thank you for playing",
                &["steam_award_nomination_request".into()]
            ),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Community event", &["sale".into()]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Save 60% during the Steam Autumn Sale!", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("50% Off This Weekend Only", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Try our game at Steam Next Fest", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Announcing the Deluxe Edition & Soundtrack Bundle", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Nominate us for the Steam Awards 2026!", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Vote for us in the Golden Joystick Awards", &[]),
            NewsKind::Promo
        );
        assert_eq!(
            classify_kind("Add our upcoming sequel to your wishlist!", &[]),
            NewsKind::Promo
        );
        assert!(NewsKind::Promo.is_promo());
        assert!(!NewsKind::News.is_promo());
        assert!(!NewsKind::PatchNotes.is_promo());
    }

    #[test]
    fn classifies_visual_news_badges() {
        assert_eq!(
            classify_badge(NewsKind::PatchNotes, "Hotfix #31", &[]),
            NewsBadge::PatchNotes
        );
        assert_eq!(
            classify_badge(NewsKind::PatchNotes, "Patch 1.2 Live!", &[]),
            NewsBadge::Update
        );
        assert_eq!(
            classify_badge(
                NewsKind::PatchNotes,
                "Patch 1.2 Live!",
                &["patchnotes".into()]
            ),
            NewsBadge::PatchNotes
        );
        assert_eq!(
            classify_badge(
                NewsKind::News,
                "More Info About What's Coming in the Next Patch",
                &[]
            ),
            NewsBadge::DevBlog
        );
        assert_eq!(
            classify_badge(NewsKind::News, "Celebrating 2.5 million players!", &[]),
            NewsBadge::News
        );
        assert_eq!(
            classify_badge(NewsKind::Promo, "50% Off This Weekend", &[]),
            NewsBadge::Promo
        );
    }

    #[tokio::test]
    async fn fetches_news_handles_absent_and_rate_limit() {
        let server = TestServer::start(|req| {
            if req.path.contains("appid=1086940") {
                assert!(req.path.contains("feeds=steam_community_announcements"));
                Resp::json(json!({
                    "appnews": {
                        "appid": 1086940,
                        "newsitems": [
                            {
                                "gid": "100",
                                "title": "Community Spotlight",
                                "url": "https://store.steampowered.com/news/app/1086940",
                                "is_external_url": false,
                                "author": "Larian",
                                "contents": "[h2]Hello[/h2] world",
                                "feedlabel": "Community Announcements",
                                "date": 1700000100,
                                "feedname": "steam_community_announcements",
                                "appid": 1086940,
                                "tags": ["mod_reviewed"]
                            },
                            {
                                "gid": "200",
                                "title": "Hotfix #36 Now Live!",
                                "url": "https://store.steampowered.com/news/app/1086940",
                                "is_external_url": false,
                                "author": "Larian",
                                "contents": "Fixed Act 3 crash",
                                "feedlabel": "Community Announcements",
                                "date": 1700000900,
                                "feedname": "steam_community_announcements",
                                "appid": 1086940,
                                "tags": ["patchnotes"]
                            }
                        ]
                    }
                }))
            } else if req.path.contains("appid=429") {
                Resp::status(429)
            } else {
                Resp::status(404)
            }
        });
        let api = Client::with_endpoints(Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        })
        .unwrap();

        let items = api.app_news(1086940, 10, 0).await.unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].gid, "200");
        assert_eq!(items[0].kind, NewsKind::PatchNotes);
        assert_eq!(items[1].gid, "100");
        assert_eq!(items[1].kind, NewsKind::News);

        let missing = api.app_news(999999, 5, 0).await.unwrap();
        assert!(missing.is_empty());

        let err = api.app_news(429, 5, 0).await.unwrap_err();
        assert_eq!(
            err.downcast_ref::<SteamError>(),
            Some(&SteamError::RateLimited)
        );
    }
}
