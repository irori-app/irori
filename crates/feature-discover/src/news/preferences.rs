//! Restore filters before loading the first page. Coalesce slow batch updates.
use super::*;

impl NewsSection {
    pub(super) fn restore_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.my_games.initial_loading = true;
        let task = spawn_blocking_task(cx, |b| b.ensure_news_watermark());
        cx.spawn_in(window, async move |this, cx| {
            let state = task.await.unwrap_or_default();
            if let Err(error) = this.update_in(cx, |this, window, cx| {
                if this.visit_marked {
                    return;
                }
                let mut scope = state.scope.clone();
                let lib = models(cx).library.read(cx);
                if let NewsScope::Collection(ref cat) = scope
                    && !irori_ui::categories::entries(&lib.user, &lib.categories)
                        .iter()
                        .any(|entry| &entry.category == cat)
                {
                    scope = NewsScope::Installed;
                }
                if this.load_gen == 0 {
                    this.my_games.scope = scope;
                }
                this.my_games.session_last_visited_at = state.last_visited_at;
                this.visit_marked = true;
                this.gaming.prefs = state.press.clone();
                this.news_state = state;
                this.rebuild_gaming_library_matches(cx);
                if this.subtab == NewsSubTab::MyGames && this.load_gen == 0 {
                    this.load_my_games(false, window, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("News view closed: {error}");
            }
        })
        .detach();
    }

    pub(super) fn save_news(&self, cx: &App) {
        let scope = self.my_games.scope.clone();
        let press = self.gaming.prefs.clone();
        crate::common::backend_op(cx, move |b| b.save_news_preferences(scope, press));
    }

    pub(super) fn batch_progress(
        &mut self,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<tokio::sync::watch::Sender<Option<NewsFeedSnapshot>>> {
        self.my_games.progress = None;
        self.my_games.received_progress = false;
        if self.my_games.scope != NewsScope::All && !self.my_games.snapshot.entries.is_empty() {
            return None;
        }
        let (tx, mut rx) = tokio::sync::watch::channel(None::<NewsFeedSnapshot>);
        self.my_games.progress = Some(cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let snap = rx.borrow_and_update().clone();
                if let Some(snap) = snap
                    && this
                        .update(cx, |this, cx| {
                            if this.load_gen == generation && this.my_games.refreshing {
                                this.my_games.received_progress = true;
                                this.my_games.initial_loading = false;
                                this.apply_my_games_snapshot(snap, true);
                                cx.notify();
                            }
                        })
                        .is_err()
                {
                    break;
                }
            }
        }));
        Some(tx)
    }
}
