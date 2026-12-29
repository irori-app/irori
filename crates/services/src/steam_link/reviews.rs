//! Review score freshness for the background queue.
use super::*;
impl Backend {
    pub(super) async fn read_steam_page(
        &self,
        app: u32,
        language: &str,
        stale_on_error: bool,
        force: bool,
    ) -> Result<Option<SteamPage>> {
        let path = details_file(app, language);
        let read = path.clone();
        let cached: Option<SteamPage> =
            irori_core::task::spawn_blocking(move || json_store::read(&read).ok().flatten())
                .await
                .ok()
                .flatten();
        let now = util::unix_now();
        if !force
            && let Some(page) = cached
                .as_ref()
                .filter(|p| now.saturating_sub(p.fetched) < DETAILS_FRESH_FOR.as_secs())
        {
            return Ok(Some(page.clone()));
        }
        let fetched = match self.steam_links.client()?.app_details(app, language).await {
            Ok(found) => found,
            // An old page beats none while Steam is out of reach.
            Err(e) if stale_on_error && cached.is_some() => {
                tracing::debug!("Steam details: {e:#}");
                return Ok(cached);
            }
            Err(e) => return Err(e),
        };
        let page = fetched.map(|d| SteamPage {
            fetched: now,
            description: d.description().trim().to_owned(),
            genres: d.genres.iter().map(|g| g.description.clone()).collect(),
            release_date: d.release_date.date.trim().to_owned(),
            screenshots: crate::media::steam::screenshots_of(&d),
            videos: crate::media::steam::videos_of(&d),
            metacritic: d
                .metacritic
                .as_ref()
                .and_then(|m| u8::try_from(m.score).ok())
                .filter(|s| (1..=100).contains(s)),
            age_ratings: crate::media::steam::age_ratings_of(&d),
        });
        let stored = page.clone().unwrap_or(SteamPage {
            fetched: now,
            ..Default::default()
        });
        let written =
            irori_core::task::spawn_blocking(move || json_store::write_compact(&path, &stored))
                .await;
        if let Ok(Err(e)) | Err(e) = written.map_err(anyhow::Error::from) {
            tracing::warn!("caching Steam details: {e:#}");
        }
        Ok(page)
    }
}

impl Backend {
    /// Distinguish a valid store page without a rating from a missing page.
    pub(crate) async fn steam_review_scores(
        &self,
        app: u32,
        recheck: bool,
    ) -> Result<Option<irori_core::ReviewScores>> {
        Ok(self
            .read_steam_page(app, "english", false, recheck)
            .await?
            .filter(|p| {
                p.metacritic.is_some()
                    || util::unix_now().saturating_sub(p.fetched) < DETAILS_FRESH_FOR.as_secs()
            })
            .map(|p| irori_core::ReviewScores {
                metacritic: p.metacritic.and_then(irori_core::ReviewScores::normalize),
                ..Default::default()
            }))
    }
}

/// Check the store cache before consuming a slot on the Steam request clock.
/// A fresh page without a critic score is also a cache hit.
pub(crate) async fn cached_review(app: u32) -> Option<irori_core::ReviewScores> {
    let path = details_file(app, "english");
    irori_core::task::spawn_blocking(move || {
        let page = json_store::read::<SteamPage>(&path).ok()??;
        (util::unix_now().saturating_sub(page.fetched) < DETAILS_FRESH_FOR.as_secs()).then(|| {
            irori_core::ReviewScores {
                metacritic: page
                    .metacritic
                    .and_then(irori_core::ReviewScores::normalize),
                ..Default::default()
            }
        })
    })
    .await
    .ok()
    .flatten()
}
