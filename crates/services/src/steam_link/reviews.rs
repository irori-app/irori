//! Review score freshness for the background queue.
use super::*;
impl Backend {
    /// Distinguish a valid store page without a rating from a missing page.
    pub(crate) async fn steam_review_scores(
        &self,
        app: u32,
    ) -> Result<Option<irori_core::ReviewScores>> {
        Ok(self
            .steam_page(app, "english")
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

    /// The parts of app `app`'s store page a linked game uses, cached a week.
}
