//! Background title matching yields between titles. Explicit linking stays available.
use super::*;

impl Backend {
    /// Search Steam by title for games that need it, while
    /// `iroriSteamTitleMatch` is on (after a library rebuild). Returns
    /// whether a game's app changed. One round runs at a time.
    pub(crate) async fn match_steam_titles(
        &self,
        games: &[Arc<GameInfo>],
        ticket: &irori_core::activity::Speculation,
    ) -> bool {
        if !self.settings.app().steam_title_match {
            return false;
        }
        let wanting = self.steam_links.wanting_title(games, util::unix_now());
        if wanting.is_empty() || self.steam_links.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let report = self.link_titles(&wanting, Some(ticket)).await;
        self.steam_links.busy.store(false, Ordering::Release);
        report.linked > 0
    }

    pub(super) async fn link_titles(
        &self,
        games: &[Arc<GameInfo>],
        ticket: Option<&irori_core::activity::Speculation>,
    ) -> TitleLinkReport {
        let mut report = TitleLinkReport::default();
        let client = match self.steam_links.client() {
            Ok(c) => c,
            Err(e) => {
                report.failed = Some(format!("{e:#}"));
                return report;
            }
        };
        for (i, game) in games.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(TITLE_SPACING).await;
            }
            if ticket.is_some_and(|t| {
                !t.valid() || !self.is_online() || !self.settings.app().steam_title_match
            }) {
                break;
            }
            let year = release_year(&self.library(), game);
            match Self::find_by_title(&client, &game.title, year).await {
                Ok(app) => {
                    self.steam_links.note_title(
                        &game.id().key(),
                        &game.title,
                        app,
                        util::unix_now(),
                    );
                    if app.is_some() {
                        report.linked += 1;
                    } else {
                        report.not_found += 1;
                    }
                }
                Err(e) => {
                    tracing::info!("Steam title search: {e:#}");
                    report.failed = Some(format!("{e:#}"));
                    break;
                }
            }
        }
        report
    }
}
