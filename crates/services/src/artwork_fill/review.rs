//! Hold artwork suggestions in memory until the user applies them.
//! Library shortcuts, metadata refresh and automatic fills keep their direct path.
use super::*;

/// Artwork review actions issued from Settings or the shared summary.
pub enum ArtworkReviewAction {
    Search { ids: Vec<GameId>, force_retry: bool },
    Apply(u64),
    Discard(u64),
    DismissSummary,
}

pub(super) struct Review {
    pub(super) state: ArtworkFillState,
    summary: ArtworkFillSummary,
    suggestions: Vec<(GameId, ExtraInfo)>,
}
impl Review {
    fn new(summary: ArtworkFillSummary, suggestions: Vec<(GameId, ExtraInfo)>) -> Self {
        let state = ArtworkFillState::Review {
            revision: summary.revision,
            games: suggestions.len(),
            covers: suggestions
                .iter()
                .filter(|(_, v)| v.art_cover.is_some())
                .count(),
            backgrounds: suggestions
                .iter()
                .filter(|(_, v)| v.art_background.is_some())
                .count(),
        };
        Self {
            state,
            summary,
            suggestions,
        }
    }
}

pub(super) fn has_images(v: &ExtraInfo) -> bool {
    [
        &v.art_cover,
        &v.art_square,
        &v.art_background,
        &v.art_wide,
        &v.art_logo,
        &v.art_icon,
    ]
    .iter()
    .any(|u| u.as_deref().is_some_and(|s| !s.trim().is_empty()))
}

impl Backend {
    pub(super) fn reviewable_slots(
        &self,
        game: &GameInfo,
        overrides: Option<&GameOverrides>,
    ) -> [bool; 6] {
        let mut needed = missing_art_slots(game, overrides);
        let id = game.id();
        let key = id.key();
        if !needed[0]
            && crate::store_facts::is_speculative_libretro_cover(game)
            && overrides.is_none_or(|o| {
                !o.cleared_art.contains(&ArtSlotKind::Cover) && o.art_cover.is_none()
            })
            && self
                .store_facts
                .learned_art_slot(&key, ArtSlotKind::Cover)
                .is_none()
        {
            needed[0] = true;
        }
        needed
    }

    pub fn artwork_review(&self, action: ArtworkReviewAction) {
        match action {
            ArtworkReviewAction::Search { ids, force_retry } => {
                let b = self.clone();
                self.spawn(async move {
                    b.run_coordinated_artwork_fill(
                        ids,
                        ArtworkFillKind::LibraryBacklog,
                        force_retry,
                        true,
                    )
                    .await;
                });
            }
            ArtworkReviewAction::Apply(revision) => {
                let b = self.clone();
                self.spawn(async move {
                    b.resolve_artwork_review(revision, true);
                });
            }
            ArtworkReviewAction::Discard(revision) => self.resolve_artwork_review(revision, false),
            ArtworkReviewAction::DismissSummary => self.dismiss_artwork_fill_summary(),
        }
    }

    /// Only the current revision may be accepted or discarded.
    pub(super) fn resolve_artwork_review(&self, revision: u64, apply: bool) {
        let mut guard = self.artwork_fill.inner.lock();
        if matches!(guard.state, ArtworkFillState::Running { .. })
            || guard
                .pending
                .as_ref()
                .is_none_or(|s| s.summary.revision != revision)
        {
            return;
        }
        let Some(Review {
            mut summary,
            suggestions,
            ..
        }) = guard.pending.take()
        else {
            return;
        };
        guard.applying = apply;
        drop(guard);
        if apply {
            let mut undo = Vec::new();
            for (id, mut found) in suggestions {
                let Some(game) = self.game(&id) else { continue };
                let key = id.key();
                let user = self.userdata.snapshot();
                let needed = self.reviewable_slots(&game, user.overrides.get(&key));
                strip_disallowed(&mut found, needed);
                if !has_images(&found) {
                    continue;
                }
                let (added, previous) =
                    self.store_facts
                        .commit_artwork_update(&key, &found, util::unix_now());
                if added {
                    undo.push(ArtworkUndoEntry { key, previous });
                }
            }
            if !undo.is_empty() {
                self.rebuild_library();
            }
            summary.filled_games = undo.len();
            summary.can_undo = !undo.is_empty();
            summary.revision = self.artwork_fill.revision.fetch_add(1, Ordering::Relaxed) + 1;
            let mut guard = self.artwork_fill.inner.lock();
            guard.last_undo = undo;
            guard.state = ArtworkFillState::Finished(summary);
            guard.applying = false;
        }
        self.wake_pending_artwork();
        self.bus.emit(Event::ArtworkFillChanged);
    }
    pub(super) async fn run_coordinated_artwork_fill(
        &self,
        ids: Vec<GameId>,
        kind: ArtworkFillKind,
        force_retry: bool,
        review: bool,
    ) {
        let cancel = CancellationToken::new();
        let automatic = kind == ArtworkFillKind::AutoNewGames;
        let generation;
        let activity = self.activity.snapshot();
        {
            let mut guard = self.artwork_fill.inner.lock();
            if automatic
                && (guard.applying
                    || guard.pending.is_some()
                    || matches!(guard.state, ArtworkFillState::Running { .. })
                    || !self.activity.maintenance_ready())
            {
                drop(guard);
                self.defer_artwork(ids);
                return;
            }
            if guard.applying || (review && guard.pending.is_some()) {
                return;
            }
            if let ArtworkFillState::Running { kind: active, .. } = guard.state
                && active != ArtworkFillKind::AutoNewGames
                && (review
                    || kind == ArtworkFillKind::Metadata
                    || matches!(
                        active,
                        ArtworkFillKind::Metadata | ArtworkFillKind::LibraryBacklog
                    ))
            {
                return;
            }
            guard.generation = guard.generation.wrapping_add(1);
            generation = guard.generation;
            guard.cancel.cancel();
            guard.cancel = cancel.clone();
            guard.state = ArtworkFillState::Running {
                kind,
                completed: 0,
                total: ids.len(),
                filled_games: 0,
                no_match: 0,
            };
        }
        self.bus.emit(Event::ArtworkFillChanged);

        let b_progress = self.clone();
        let progress = move |p: ArtworkFillProgress| {
            let mut guard = b_progress.artwork_fill.inner.lock();
            if guard.generation != generation {
                return;
            }
            if matches!(guard.state, ArtworkFillState::Running { .. }) {
                guard.state = ArtworkFillState::Running {
                    kind,
                    completed: p.completed,
                    total: p.total,
                    filled_games: p.filled_games,
                    no_match: p.no_match,
                };
            }
            drop(guard);
            b_progress.bus.emit(Event::ArtworkFillChanged);
        };
        let mut candidates = Vec::new();
        let mut deferred = false;
        let report = if kind == ArtworkFillKind::Metadata {
            self.refresh_ordered_library(&ids, cancel, progress).await
        } else {
            let mut changes = self.activity.subscribe();
            let mut work = std::pin::pin!(self.find_missing_artwork(
                &ids,
                force_retry,
                cancel.clone(),
                progress,
                review.then_some(&mut candidates),
            ));
            tokio::select! {
                biased;
                _=async {changes.wait_for(|s|s.revision!=activity.revision).await.is_ok()}, if automatic => {
                    // Let the active provider finish. A cancellation must
                    // never be committed as a negative result.
                    deferred = !cancel.is_cancelled();
                    cancel.cancel();
                    work.await
                }
                report=&mut work => report,
            }
        };

        let rev = self.artwork_fill.revision.fetch_add(1, Ordering::Relaxed) + 1;
        let can_undo = !report.undo_entries.is_empty();
        let summary = ArtworkFillSummary {
            revision: rev,
            kind: Some(kind),
            attempted: report.attempted,
            filled_games: report.filled_games,
            no_match: report.no_match,
            skipped_complete: report.skipped_complete,
            cancelled: report.cancelled,
            offline: report.offline,
            can_undo,
            undone: false,
        };
        {
            let mut guard = self.artwork_fill.inner.lock();
            if guard.generation != generation {
                drop(guard);
                if automatic {
                    self.defer_artwork(ids);
                }
                return;
            }
            if review && !report.cancelled && !guard.cancel.is_cancelled() && !candidates.is_empty()
            {
                guard.pending = Some(Review::new(summary, candidates));
                guard.state = ArtworkFillState::Idle;
            } else {
                guard.last_undo = report.undo_entries;
                guard.state = if kind == ArtworkFillKind::AutoNewGames && report.attempted == 0 {
                    ArtworkFillState::Idle
                } else {
                    ArtworkFillState::Finished(summary)
                };
            }
        }
        if automatic && (deferred || report.offline) {
            self.defer_artwork(ids);
        } else {
            self.wake_pending_artwork();
        }
        self.bus.emit(Event::ArtworkFillChanged);
    }
}
