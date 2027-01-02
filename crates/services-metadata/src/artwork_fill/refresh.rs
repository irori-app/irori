//! Optional refresh using the configured metadata priority.
use super::*;
impl MetadataService {
    pub(crate) async fn refresh_ordered_library(
        &self,
        ids: &[GameId],
        cancel: CancellationToken,
        progress: impl Fn(ArtworkFillProgress),
    ) -> ArtworkFillReport {
        let order = self.settings.app().ordered_sources();
        let mut report = ArtworkFillReport::default();
        for id in ids {
            if self.working_offline() || (!self.isolated && !self.is_online()) {
                report.offline = true;
                break;
            }
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let outcome = tokio::select! {
                ()=cancel.cancelled()=>{report.cancelled=true;break;},
                outcome=Box::pin(self.prioritized_metadata(id,&order,true))=>outcome
            };
            report.attempted += 1;
            match outcome {
                Ok((_, true)) => {
                    report.filled_games += 1;
                    self.bus.emit(Event::GameChanged(id.clone()));
                }
                Ok((_, false)) => report.skipped_complete += 1,
                Err(e) => {
                    tracing::debug!("metadata refresh: {e}");
                    report.no_match += 1;
                }
            }
            progress(ArtworkFillProgress {
                completed: report.attempted,
                total: ids.len(),
                filled_games: report.filled_games,
                no_match: report.no_match,
            });
            tokio::time::sleep(LOOKUP_SPACING).await;
        }
        if report.filled_games > 0 {
            self.rebuild_library();
        }
        report
    }
}
