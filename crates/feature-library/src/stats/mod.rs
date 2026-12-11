//! The Activity page (formerly Stats), in four focused tabs beneath a pinned
//! 1-row hub header:
//!
//! - **Overview**: play time in a week, month, year or all time, against the
//!   period before; days played, streak and sessions; a chart stacked by game
//!   with an interactive 365-day hearth heatmap view; pulse chips & next
//!   milestones; a ranked podium of the most played games; and the library's
//!   achievements showcase.
//! - **Journeys**: a lane per game over the period (days played, where it
//!   started, beaten or abandoned), aligned daily concurrency strip, days to
//!   beat and pace; a week shows its month.
//! - **Backlog**: the games beaten and abandoned in a year on a visual cover
//!   timeline, the yearly goal ring and pace, the library status bar, and a
//!   2×2 Bento of Up next, Quiet on the shelf, The pile and How Long To Beat.
//! - **Memories**: unified Captures (screenshots & clips with native Lightbox)
//!   and Journal (searchable day notes), anchored by a compact "A year ago"
//!   strip when history reaches back a year.
//!
//! The Year in review opens from the hub header; it is its own full-window
//! route (`year_view`, `year_stories`, `year_card`).
//!
//! Any game on the page opens its breakdown sheet (`sheet`, `sheet_view`).

mod achievements_view;
pub(crate) mod album;
mod album_view;
pub(crate) mod backlog;
mod backlog_extras_view;
mod backlog_timeline;
mod backlog_view;
pub(crate) mod discoveries;
mod heatmap_view;
mod hero;
pub(crate) mod journal;
mod journal_view;
pub(crate) mod journeys;
mod journeys_lane;
mod journeys_view;
mod lightbox_view;
pub(crate) mod model;
pub(crate) mod overview;
mod overview_podium;
mod overview_pulse;
mod overview_view;
pub(crate) mod period;
pub(crate) mod sheet;
mod sheet_view;
mod text;
pub(crate) mod year;
mod year_card;
mod year_primitives;
mod year_stories;
pub(crate) mod year_view;

use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{VirtualListScrollHandle, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ListAlignment, ListState, ParentElement as _, Pixels, Render, Size,
    Styled as _, Subscription, Window, div, px,
};
use irori_core::GameId;
use irori_services::{LibrarySnapshot, ScreenshotIndex, UserData};
use irori_ui::art::LruImageCache;
use irori_ui::components::EmptyState;
use irori_ui::focus_zones::{NextTab, PrevTab, ZoneSlot, register_zone};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use album::{Album, Shot};
use album_view::{AlbumItem, GridLayout};
use backlog::Backlog;
use model::History;
use overview::Overview;
use period::{Period, Span};

/// Top-level tabs of the Activity hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Overview,
    Journeys,
    Backlog,
    Memories,
}

impl Tab {
    const ALL: [Self; 4] = [
        Self::Overview,
        Self::Journeys,
        Self::Backlog,
        Self::Memories,
    ];
}

/// Active sub-view inside the Memories tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MemoriesMode {
    #[default]
    Captures,
    Journal,
}

/// Media type filter inside Memories -> Captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum AlbumMediaFilter {
    #[default]
    All,
    Photos,
    Clips,
}

pub struct StatsView {
    #[cfg(test)]
    pub(crate) focus: FocusHandle,
    #[cfg(not(test))]
    focus: FocusHandle,
    #[cfg(test)]
    pub(crate) tab: Tab,
    #[cfg(not(test))]
    tab: Tab,
    memories_mode: MemoriesMode,
    span: Span,
    /// The period picked with ‹ ›; `None` shows the current one of `span`,
    /// which moves on by itself as days pass.
    picked: Option<Period>,
    /// The backlog's year; `None` is the current one.
    year: Option<i32>,
    /// `None` until the history is first read.
    history: Option<Arc<History>>,
    overview: Option<Overview>,
    /// Toggle between stacked bars and 365-day hearth heatmap on Overview.
    overview_heatmap: bool,
    /// Series index spotlighted in the Overview stacked bar chart.
    overview_highlight: Option<usize>,
    /// Whether the `#7..#12` expansion row under the Most played podium is open.
    overview_show_all_top: bool,
    backlog: Option<Backlog>,
    /// The period's journeys; `None` until the history is first read.
    journeys: Option<Arc<journeys::Journeys>>,
    lane_filter: journeys::LaneFilter,
    lane_sort: journeys::LaneSort,
    journey_sizes: Rc<Vec<Size<Pixels>>>,
    journey_scroll: VirtualListScrollHandle,
    /// What stood out in the period, its milestones and a year ago.
    discoveries: Option<Arc<discoveries::Discoveries>>,
    /// The backlog's queue, shelf, pile and How Long To Beat cards.
    backlog_extras: Option<backlog::Extras>,
    /// The user's screenshots; `None` until first read.
    screenshots: Option<Arc<ScreenshotIndex>>,
    album: Option<Album>,
    /// The game the album shows alone.
    album_game: Option<GameId>,
    /// Media filter (All / Photos / Clips) inside Memories -> Captures.
    album_media: AlbumMediaFilter,
    /// The screenshots the album's grid shows.
    album_shown: Arc<Vec<Shot>>,
    /// What the album's list holds, and each entry's size.
    album_items: Rc<Vec<AlbumItem>>,
    album_sizes: Rc<Vec<Size<Pixels>>>,
    album_layout: GridLayout,
    /// The album's width, measured while drawing.
    album_width: Pixels,
    album_scroll: VirtualListScrollHandle,
    /// Open native lightbox index into `album_shown`.
    lightbox: Option<usize>,
    /// The journal sub-view's notes; `None` until the history is first read.
    journal: Option<Arc<journal::JournalPage>>,
    /// The journal sub-view's search field.
    journal_query: Entity<InputState>,
    /// Measured-height list state for Memories -> Journal.
    journal_list_state: ListState,
    /// Years with play, newest first, for the Year in review.
    years: Vec<i32>,
    /// Every game's achievements, summed up; `None` until first read.
    achievements: Option<Arc<irori_services::AchievementIndex>>,
    /// "Check played games" is asking the stores.
    achievements_scanning: bool,
    /// Library revision and user data the numbers were derived from.
    seen: Option<(u64, Arc<UserData>)>,
    images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl StatsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sessions = models(cx).sessions.clone();
        let library = models(cx).library.clone();
        let journal_query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("library.stats.journal.search")));
        let subscriptions = vec![
            cx.subscribe(&journal_query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.derive_journal(cx);
                }
            }),
            // A finished session adds to the history.
            cx.observe_in(&sessions, window, |this, _, _, cx| this.reload(cx)),
            // A library refresh (which games count), playtime synced from the
            // stores and play statuses change the numbers too; the model
            // notifies for much else.
            cx.observe_in(&library, window, |this, library, _, cx| {
                let l = library.read(cx);
                let same = this.seen.as_ref().is_some_and(|(revision, user)| {
                    *revision == l.snapshot.revision && Arc::ptr_eq(user, &l.user)
                });
                if !same {
                    this.derive(cx);
                }
            }),
        ];
        let mut view = Self {
            focus: cx.focus_handle(),
            tab: Tab::Overview,
            memories_mode: MemoriesMode::Captures,
            span: Span::Month,
            picked: None,
            year: None,
            history: None,
            overview: None,
            overview_heatmap: false,
            overview_highlight: None,
            overview_show_all_top: false,
            backlog: None,
            backlog_extras: None,
            discoveries: None,
            journeys: None,
            lane_filter: journeys::LaneFilter::default(),
            lane_sort: journeys::LaneSort::default(),
            journey_sizes: Rc::default(),
            journey_scroll: VirtualListScrollHandle::new(),
            screenshots: None,
            album: None,
            album_game: None,
            album_media: AlbumMediaFilter::All,
            album_shown: Arc::default(),
            album_items: Rc::default(),
            album_sizes: Rc::default(),
            album_layout: GridLayout::for_width(0.),
            album_width: px(0.),
            album_scroll: VirtualListScrollHandle::new(),
            lightbox: None,
            journal: None,
            journal_query,
            journal_list_state: ListState::new(0, ListAlignment::Top, px(280.)),
            years: Vec::new(),
            achievements: None,
            achievements_scanning: false,
            seen: None,
            images: LruImageCache::new(48, cx),
            _subscriptions: subscriptions,
        };
        view.reload(cx);
        view
    }

    pub(super) fn today() -> NaiveDate {
        Local::now().date_naive()
    }

    /// The period the active view shows.
    pub(crate) fn period(&self) -> Period {
        self.picked.unwrap_or_else(|| {
            let first = self.history.as_ref().and_then(|h| h.first_day());
            Period::containing(self.span, Self::today(), first)
        })
    }

    pub(super) fn year(&self) -> i32 {
        self.year.unwrap_or_else(|| Self::today().year())
    }

    /// Read the history and the screenshots (off the UI thread), then derive
    /// the numbers.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_achievements(cx);
        let b = backend(cx);
        let shots = irori_ui::state::run_infallible(cx, {
            let b = b.clone();
            async move {
                let task = b.spawn_blocking({
                    let b = b.clone();
                    move || b.screenshots()
                });
                task.await.ok().map(Arc::new)
            }
        });
        cx.spawn(async move |this, cx| {
            if let Some(Some(index)) = shots.await {
                let _ = this.update(cx, |this, cx| {
                    this.screenshots = Some(index);
                    this.derive_album(cx);
                });
            }
        })
        .detach();
        let task = irori_ui::state::run_infallible(cx, async move {
            Arc::new(History::new(b.visible_sessions(), model::local_start))
        });
        cx.spawn(async move |this, cx| {
            if let Some(history) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.history = Some(history);
                    this.derive(cx);
                });
            }
        })
        .detach();
    }

    /// Derive every tab's numbers for the chosen period and year.
    fn derive(&mut self, cx: &mut Context<Self>) {
        let (snapshot, user) = {
            let library = models(cx).library.read(cx);
            (library.snapshot.clone(), library.user.clone())
        };
        self.seen = Some((snapshot.revision, user.clone()));
        let Some(history) = self.history.clone() else {
            return;
        };
        let today = Self::today();
        self.overview = Some(overview::compute(
            &history,
            self.period(),
            &user.playtime,
            |id| snapshot.get(id).is_some(),
            today,
        ));
        self.journeys = Some(Arc::new(journeys::compute(
            &history,
            self.period(),
            &user,
            |id| snapshot.get(id).is_some(),
            today,
        )));
        self.discoveries = self.overview.as_ref().map(|o| {
            Arc::new(discoveries::compute(
                &history,
                o,
                &user,
                |id| snapshot.get(id).is_some(),
                today,
            ))
        });
        let query = self.journal_query.read(cx).value().to_string();
        let journal_page = Arc::new(journal::compute(
            &user.journal,
            &history,
            self.period(),
            |id| snapshot.get(id).is_some(),
            today,
            &query,
        ));
        self.journal = Some(journal_page);
        self.sync_journal_list_state();
        let mut years: Vec<i32> = history.sessions.iter().map(|p| p.day.year()).collect();
        years.dedup();
        years.reverse();
        self.years = years;
        let keys = deduplicated_library_keys(&snapshot, &user, &history);
        let backlog = backlog::compute(
            &history,
            &user,
            keys.iter().map(String::as_str),
            self.year(),
            today,
        );
        // Main-story hours learned with games' wiki info, kept in memory.
        let hltb = backend(cx).hltb_times();
        self.backlog_extras = Some(backlog::extras(
            &history,
            &user,
            keys.iter().map(String::as_str),
            &backlog.beaten,
            &hltb.hours,
            self.year(),
            today,
        ));
        self.backlog = Some(backlog);
        if let Some(index) = &self.screenshots {
            self.album = Some(album::compute(
                index,
                self.period(),
                |id| snapshot.get(id).is_some(),
                album::local_day,
                today,
            ));
            self.refresh_album_shown();
        }
        cx.notify();
    }

    /// Recompute only the Memories -> Journal search results so typing in the
    /// search box does not recompute Overview, Journeys, or Backlog.
    fn derive_journal(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.clone() else {
            return;
        };
        let (snapshot, user) = {
            let library = models(cx).library.read(cx);
            (library.snapshot.clone(), library.user.clone())
        };
        let query = self.journal_query.read(cx).value().to_string();
        self.journal = Some(Arc::new(journal::compute(
            &user.journal,
            &history,
            self.period(),
            |id| snapshot.get(id).is_some(),
            Self::today(),
            &query,
        )));
        self.sync_journal_list_state();
        cx.notify();
    }

    /// Recompute only the Memories -> Captures album when the screenshot index arrives.
    fn derive_album(&mut self, cx: &mut Context<Self>) {
        let Some(index) = &self.screenshots else {
            return;
        };
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        self.album = Some(album::compute(
            index,
            self.period(),
            |id| snapshot.get(id).is_some(),
            album::local_day,
            Self::today(),
        ));
        self.refresh_album_shown();
        cx.notify();
    }

    pub(super) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.lightbox = None;
        cx.notify();
    }

    /// Cycle top-level Activity tabs via gamepad `LB` / `RB` (`PrevTab` / `NextTab`).
    fn step_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ix = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(Tab::ALL.len() as isize) as usize;
        if let Some(&tab) = Tab::ALL.get(next) {
            self.set_tab(tab, cx);
        }
    }

    /// Jump directly to a specific period (used by chart bar and heatmap day drill-down).
    pub(super) fn focus_period(
        &mut self,
        span: Span,
        period: Period,
        heatmap: bool,
        cx: &mut Context<Self>,
    ) {
        let today = Self::today();
        self.span = span;
        self.picked = (!period.is_current(today)).then_some(period);
        self.overview_highlight = None;
        self.overview_heatmap = heatmap;
        self.album_media = AlbumMediaFilter::All;
        self.lightbox = None;
        self.derive(cx);
    }

    /// Period stepped by `<` / `>` in the active tab (`Journeys` promotes `Week` to `Month`).
    fn active_period(&self) -> Period {
        if self.tab == Tab::Journeys {
            journeys::shown_period(self.period())
        } else {
            self.period()
        }
    }

    pub(super) fn set_memories_mode(&mut self, mode: MemoriesMode, cx: &mut Context<Self>) {
        self.memories_mode = mode;
        self.lightbox = None;
        self.sync_journal_list_state();
        cx.notify();
    }

    pub(crate) fn set_span(&mut self, span: Span, cx: &mut Context<Self>) {
        self.span = span;
        self.picked = None;
        self.overview_highlight = None;
        self.overview_heatmap = span == Span::Year;
        self.album_media = AlbumMediaFilter::All;
        self.lightbox = None;
        self.derive(cx);
    }

    /// Show the period or year before (`-1`) or after (`1`).
    pub(crate) fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        let today = Self::today();
        self.overview_highlight = None;
        self.lightbox = None;
        match self.tab {
            Tab::Overview | Tab::Journeys | Tab::Memories => {
                let period = self.active_period();
                let to = if by < 0 {
                    period.previous()
                } else {
                    period.next(today)
                };
                if let Some(to) = to {
                    self.picked = (!to.is_current(today)).then_some(to);
                }
            }
            Tab::Backlog => {
                let year = self.year() + by;
                self.year = (year != today.year()).then_some(year);
            }
        }
        self.derive(cx);
    }

    /// Whether ‹ and › lead anywhere: back while the history (or a status
    /// date, or a screenshot, or a journal entry) reaches further, forward up
    /// to today.
    pub(super) fn can_step(&self, cx: &Context<Self>) -> (bool, bool) {
        let today = Self::today();
        let mut first = self.history.as_ref().and_then(|h| h.first_day());
        if self.tab == Tab::Memories {
            let oldest_shot = self
                .screenshots
                .as_ref()
                .and_then(|i| i.shots.last())
                .and_then(|s| album::local_day(s.taken));
            let user = models(cx).library.read(cx).user.clone();
            first = first
                .into_iter()
                .chain(oldest_shot)
                .chain(journal::first_day(&user.journal))
                .min();
        }
        match self.tab {
            Tab::Overview | Tab::Journeys | Tab::Memories => {
                let period = self.active_period();
                let back = period
                    .previous()
                    .zip(first)
                    .is_some_and(|(before, first)| before.end(today) > first);
                let forward = period.next(today).is_some_and(|after| after.start <= today);
                (back, forward)
            }
            Tab::Backlog => {
                let user = models(cx).library.read(cx).user.clone();
                let earliest = user
                    .play_status
                    .values()
                    .filter_map(|r| model::rfc3339_day(&r.since))
                    .chain(first)
                    .map(|d| d.year())
                    .min()
                    .unwrap_or(today.year());
                (self.year() > earliest, self.year() < today.year())
            }
        }
    }

    /// Whether there is nothing to show at all: no play, no statuses, no
    /// screenshots, no journal entries.
    fn is_blank(&self, cx: &Context<Self>) -> bool {
        let user = &models(cx).library.read(cx).user;
        self.history.as_ref().is_some_and(|h| h.sessions.is_empty())
            && user.playtime.values().all(|r| r.total_minutes == 0)
            && user.play_status.is_empty()
            && user.journal.is_empty()
            && self.screenshots.as_ref().is_none_or(|s| s.shots.is_empty())
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_none() || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.close_lightbox(cx),
            "left" => self.step_lightbox(-1, cx),
            "right" => self.step_lightbox(1, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus, window, cx);
        let header = self.render_hub_header(cx);
        let content: AnyElement = if self.history.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element()
        } else if self.is_blank(cx) {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    EmptyState::new(IconName::ChartColumn, t("library.stats.empty.title"))
                        .description(t("library.stats.empty.description")),
                )
                .into_any_element()
        } else {
            match self.tab {
                Tab::Journeys => div()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_journeys(window, cx))
                    .into_any_element(),
                Tab::Memories => match self.memories_mode {
                    MemoriesMode::Captures => div()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_memories_captures(window, cx))
                        .into_any_element(),
                    MemoriesMode::Journal => div()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_memories_journal(window, cx))
                        .into_any_element(),
                },
                Tab::Overview | Tab::Backlog => {
                    let body = if self.tab == Tab::Overview {
                        self.render_overview(window, cx)
                    } else {
                        self.render_backlog(window, cx)
                    };
                    div()
                        .id("stats-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(v_flex().p_6().gap_5().child(body))
                        .into_any_element()
                }
            }
        };

        v_flex()
            .image_cache(self.images.clone())
            .id("activity-page")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.step_tab(-1, cx)))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.step_tab(1, cx)))
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .size_full()
            .min_h_0()
            .child(header)
            .child(content)
            .when_some(self.lightbox, |d, ix| {
                d.child(self.render_lightbox(ix, window, cx))
            })
    }
}

/// Pick one representative `GameId::key()` per unique entry in `snapshot.games`
/// so cross-store duplicate copies (`other_copies`) never double-count in Backlog
/// totals, Unplayed counts, or The pile.
fn deduplicated_library_keys(
    snapshot: &LibrarySnapshot,
    user: &UserData,
    history: &History,
) -> Vec<String> {
    snapshot
        .games
        .iter()
        .map(|entry| {
            let default_id = entry.id();
            let copies = snapshot.copies_of(&default_id);
            if copies.len() <= 1 {
                return default_id.key();
            }
            copies
                .iter()
                .max_by(|a, b| {
                    copy_priority(a, user, history).cmp(&copy_priority(b, user, history))
                })
                .unwrap_or(&default_id)
                .key()
        })
        .collect()
}

/// Rank duplicate copies of the same game so the copy with an explicit
/// `PlayStatus` (most recently updated), else playtime or latest session,
/// represents the entry in Backlog.
fn copy_priority<'a>(
    id: &GameId,
    user: &'a UserData,
    history: &History,
) -> (u8, &'a str, u64, Option<NaiveDate>) {
    let key = id.key();
    let status_since = user.play_status.get(&key).map(|r| r.since.as_str());
    let has_status = u8::from(status_since.is_some());
    let minutes = user.playtime.get(&key).map_or(0, |r| r.total_minutes);
    let last_day = history.last_session.get(id).copied();
    (has_status, status_since.unwrap_or(""), minutes, last_day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{GameInfo, Runner};
    use irori_services::{EffectiveStatus, PlayStatus, PlayStatusRecord};

    #[test]
    fn deduplicated_library_keys_picks_active_copy_without_double_counting() {
        let gog = Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: "w3-gog".into(),
                title: "The Witcher 3".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let steam = Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: "292030".into(),
                title: "The Witcher 3".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let celeste = Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: "celeste".into(),
                title: "Celeste".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let grouped = irori_services::copies::Grouped {
            entries: vec![gog.clone(), celeste.clone()],
            others: vec![steam.clone()],
            groups: vec![Arc::from([gog.id(), steam.id()])],
        };
        let snapshot = LibrarySnapshot::new(1, grouped, std::collections::HashMap::new());
        let mut user = UserData::default();
        user.play_status.insert(
            steam.id().key(),
            PlayStatusRecord {
                status: PlayStatus::Beaten,
                since: "2026-05-01T12:00:00Z".into(),
            },
        );
        let history = History::default();
        let keys = deduplicated_library_keys(&snapshot, &user, &history);
        assert_eq!(keys, vec![steam.id().key(), celeste.id().key()]);

        let today = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        let b = backlog::compute(
            &history,
            &user,
            keys.iter().map(String::as_str),
            2026,
            today,
        );
        assert_eq!(b.library_total(), 2);
        assert_eq!(b.count(EffectiveStatus::Beaten), 1);
        assert_eq!(b.count(EffectiveStatus::NotPlayed), 1);
    }
}
