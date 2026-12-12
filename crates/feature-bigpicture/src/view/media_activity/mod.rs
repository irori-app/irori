//! Native 10-foot Media & Activity hub (`Overlay::MediaActivity`).
//!
//! 100% controller-driven console view combining Activity playtime stats,
//! Screenshots & Clips gallery with fullscreen lightbox, Library Achievements,
//! and Journal & Backlog without requiring a mouse or leaving Big Picture.

pub(crate) mod data;
mod input;
mod overlays;
mod render;
mod tabs;

use std::sync::Arc;

use chrono::Local;
use gpui_kit::{Context, ScrollHandle, Task};
use irori_core::GameId;
use irori_services::{AchievementIndex, ScreenshotIndex, Session};
use irori_ui::models;

pub(crate) use data::{
    ActivityPeriod, ActivityScope, JournalBacklogFilter, MediaActivityTab, MediaFilter,
    NoteViewEntry,
};

use super::{BigPictureView, Overlay};
use crate::nav_sound::Cue;
use crate::osk::OskState;

pub(crate) struct MediaActivityState {
    pub tab: MediaActivityTab,
    pub period: ActivityPeriod,
    pub activity_scope: ActivityScope,
    pub media_filter: MediaFilter,
    pub journal_filter: JournalBacklogFilter,
    pub media_query: String,
    pub ix: usize,
    pub loading: bool,
    pub sessions: Vec<Session>,
    pub screenshots: ScreenshotIndex,
    pub achievements: Arc<AchievementIndex>,
    pub lightbox: Option<usize>,
    pub note_reader: Option<NoteViewEntry>,
    pub osk: Option<OskState>,
    pub scroll: ScrollHandle,
    pub(super) _task: Option<Task<()>>,
}

impl MediaActivityState {
    pub(crate) fn new() -> Self {
        Self {
            tab: MediaActivityTab::Activity,
            period: ActivityPeriod::Month,
            activity_scope: ActivityScope::Installed,
            media_filter: MediaFilter::All,
            journal_filter: JournalBacklogFilter::Notes,
            media_query: String::new(),
            ix: 0,
            loading: true,
            sessions: Vec::new(),
            screenshots: ScreenshotIndex::default(),
            achievements: Arc::new(AchievementIndex::default()),
            lightbox: None,
            note_reader: None,
            osk: None,
            scroll: ScrollHandle::new(),
            _task: None,
        }
    }
}

impl BigPictureView {
    /// Open the native 10-foot Media & Activity hub and load sessions,
    /// screenshots/clips, and achievement index off the UI thread.
    pub(crate) fn open_media_activity(&mut self, cx: &mut Context<Self>) {
        let mut state = MediaActivityState::new();
        let backend = irori_ui::backend(cx);
        let b = backend.clone();
        let task = backend.spawn(async move {
            let b_sessions = b.clone();
            let b_shots = b.clone();
            let sessions_fut = irori_core::task::spawn_blocking(move || b_sessions.sessions());
            let shots_fut = irori_core::task::spawn_blocking(move || b_shots.screenshots());
            let ach_fut = b.achievement_index();
            let (sessions_res, shots_res, achievements) =
                futures::join!(sessions_fut, shots_fut, ach_fut);
            (
                sessions_res.unwrap_or_default(),
                shots_res.unwrap_or_default(),
                achievements,
            )
        });
        state._task = Some(cx.spawn(async move |this, cx| {
            let Ok((sessions, screenshots, achievements)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = &mut this.media_activity {
                    st.sessions = sessions;
                    st.screenshots = screenshots;
                    st.achievements = achievements;
                    st.loading = false;
                    cx.notify();
                }
            });
        }));
        self.media_activity = Some(state);
        self.overlay = Some(Overlay::MediaActivity);
        self.emit_cue(Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn close_media_activity(&mut self, cx: &mut Context<Self>) {
        self.media_activity = None;
        self.overlay = None;
        self.emit_cue(Cue::MenuClose, cx);
        cx.notify();
    }

    pub(super) fn jump_from_media_activity_to_game(&mut self, id: GameId, cx: &mut Context<Self>) {
        if self.find_game(&id).is_some() {
            self.media_activity = None;
            self.overlay = None;
            self.emit_cue(Cue::Confirm, cx);
            self.open_page(id, cx);
            cx.notify();
        }
    }

    pub(super) fn media_activity_item_count(&self, cx: &gpui_kit::App) -> usize {
        let Some(st) = self.media_activity.as_ref() else {
            return 0;
        };
        let lib = models(cx).library.read(cx);
        let games = &lib.snapshot.games;
        match st.tab {
            MediaActivityTab::Activity => {
                let scoped = data::games_for_activity_scope(
                    &st.activity_scope,
                    &lib.snapshot,
                    &lib.user,
                    &lib.categories,
                );
                data::compute_activity_summary(
                    &st.sessions,
                    &scoped,
                    &lib.user,
                    st.period,
                    Local::now().date_naive(),
                )
                .top_games
                .len()
            }
            MediaActivityTab::Media => {
                data::filter_captures(&st.screenshots, games, st.media_filter, &st.media_query)
                    .len()
            }
            MediaActivityTab::Achievements => data::summarize_achievements(&st.achievements, games)
                .1
                .len(),
            MediaActivityTab::JournalBacklog => match st.journal_filter {
                JournalBacklogFilter::Notes => data::collect_journal_notes(&lib.user, games).len(),
                other => data::collect_backlog_games(&lib.user, games, other).len(),
            },
        }
    }
}
