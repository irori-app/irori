//! Activity hub in four tabs (Overview, Journeys, Backlog, Memories), plus the
//! Year in review route (`year/view.rs`) and game breakdown sheet (`sheet_view`).

mod achievements_view;
pub(crate) mod album;
mod album_view;
pub(crate) mod backlog;
mod backlog_extras_view;
mod backlog_view;
pub(crate) mod discoveries;
mod heatmap_view;
mod hero;
pub(crate) mod journal;
mod journal_view;
pub(crate) mod journeys;
mod journeys_view;
mod lightbox_view;
pub(crate) mod model;
pub(crate) mod overview;
mod overview_pulse;
mod overview_view;
pub(crate) mod period;
pub(crate) mod sheet;
mod sheet_view;
pub(crate) mod text;
pub(crate) mod year;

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
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ListAlignment, ListState, ParentElement as _, Pixels, Render, Size, Styled as _,
    Subscription, Window, div, px,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MemoriesMode {
    #[default]
    Captures,
    Journal,
}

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
    picked: Option<Period>,
    year: Option<i32>,
    history: Option<Arc<History>>,
    overview: Option<Overview>,
    overview_heatmap: bool,
    overview_heatmap_data: Option<Arc<heatmap_view::YearHeatmap>>,
    overview_ach_count: usize,
    overview_ach_totals: irori_services::AchievementTotals,
    overview_highlight: Option<usize>,
    overview_show_all_top: bool,
    backlog: Option<Backlog>,
    journeys: Option<Arc<journeys::Journeys>>,
    lane_filter: journeys::LaneFilter,
    lane_sort: journeys::LaneSort,
    journey_sizes: Rc<Vec<Size<Pixels>>>,
    journey_scroll: VirtualListScrollHandle,
    discoveries: Option<Arc<discoveries::Discoveries>>,
    backlog_extras: Option<backlog::Extras>,
    screenshots: Option<Arc<ScreenshotIndex>>,
    album: Option<Album>,
    album_game: Option<GameId>,
    album_media: AlbumMediaFilter,
    album_shown: Arc<Vec<Shot>>,
    album_items: Rc<Vec<AlbumItem>>,
    album_sizes: Rc<Vec<Size<Pixels>>>,
    album_layout: GridLayout,
    album_width: Pixels,
    album_scroll: VirtualListScrollHandle,
    lightbox: Option<usize>,
    journal: Option<Arc<journal::JournalPage>>,
    journal_query: Entity<InputState>,
    journal_list_state: ListState,
    years: Vec<i32>,
    achievements: Option<Arc<irori_services::AchievementIndex>>,
    achievements_scanning: bool,
    sessions_rev: u64,
    seen: Option<(u64, Arc<UserData>)>,
    images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl StatsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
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
            cx.observe_in(&sessions, window, |this, _, _, cx| this.reload(cx)),
            cx.observe_in(&library, window, |this, library, _, cx| {
                if irori_services::sessions::stats().revision != this.sessions_rev {
                    this.reload(cx);
                    return;
                }
                let l = library.read(cx);
                let same = this.seen.as_ref().is_some_and(|(rev, user)| {
                    *rev == l.snapshot.revision && Arc::ptr_eq(user, &l.user)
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
            overview_heatmap_data: None,
            overview_ach_count: 0,
            overview_ach_totals: irori_services::AchievementTotals::default(),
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
            sessions_rev: irori_services::sessions::stats().revision,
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

    pub(crate) fn period(&self) -> Period {
        self.picked.unwrap_or_else(|| {
            Period::containing(
                self.span,
                Self::today(),
                self.history.as_ref().and_then(|h| h.first_day()),
            )
        })
    }

    pub(super) fn year(&self) -> i32 {
        self.year.unwrap_or_else(|| Self::today().year())
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.sessions_rev = irori_services::sessions::stats().revision;
        self.reload_achievements(cx);
        spawn_blocking_load(
            cx,
            |b| Arc::new(b.screenshots()),
            |this, index, cx| {
                this.screenshots = Some(index);
                this.derive_album(cx);
            },
        );
        let b = backend(cx);
        spawn_load(
            cx,
            async move { Arc::new(History::new(b.visible_sessions(), model::local_start)) },
            |this, history, cx| {
                this.history = Some(history);
                this.derive(cx);
            },
        );
    }

    pub(super) fn library_data(cx: &gpui_kit::App) -> (Arc<LibrarySnapshot>, Arc<UserData>) {
        let l = models(cx).library.read(cx);
        (l.snapshot.clone(), l.user.clone())
    }

    fn derive(&mut self, cx: &mut Context<Self>) {
        let (snapshot, user) = Self::library_data(cx);
        self.seen = Some((snapshot.revision, user.clone()));
        let Some(history) = self.history.clone() else {
            return;
        };
        let (today, period) = (Self::today(), self.period());
        let is_game = |id: &GameId| snapshot.get(id).is_some();
        let overview = overview::compute(&history, period, &user.playtime, is_game, today);
        self.journeys = Some(Arc::new(journeys::compute(
            &history, period, &user, is_game, today,
        )));
        self.discoveries = Some(Arc::new(discoveries::compute(
            &history, &overview, &user, is_game, today,
        )));
        self.overview = Some(overview);
        self.recompute_overview_heatmap(&snapshot, today);
        self.recompute_overview_achievements(&snapshot, today);
        self.recompute_journal(&history, &snapshot, &user, today, cx);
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
        let hltb = backend(cx).metadata.hltb_times();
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
        self.recompute_album(&snapshot, today);
        cx.notify();
    }

    pub(super) fn recompute_overview_heatmap(
        &mut self,
        snapshot: &LibrarySnapshot,
        today: NaiveDate,
    ) {
        if !self.overview_heatmap {
            self.overview_heatmap_data = None;
            return;
        }
        let Some(history) = &self.history else {
            self.overview_heatmap_data = None;
            return;
        };
        let year = self.heatmap_year();
        self.overview_heatmap_data = Some(Arc::new(heatmap_view::compute(
            history,
            year,
            today,
            |id| snapshot.get(id).is_some(),
        )));
    }

    fn recompute_journal(
        &mut self,
        history: &History,
        snapshot: &LibrarySnapshot,
        user: &UserData,
        today: NaiveDate,
        cx: &Context<Self>,
    ) {
        let query = self.journal_query.read(cx).value().to_string();
        self.journal = Some(Arc::new(journal::compute(
            &user.journal,
            history,
            self.period(),
            |id| snapshot.get(id).is_some(),
            today,
            &query,
        )));
        self.sync_journal_list_state();
    }

    fn recompute_album(&mut self, snapshot: &LibrarySnapshot, today: NaiveDate) {
        let Some(index) = &self.screenshots else {
            return;
        };
        self.album = Some(album::compute(
            index,
            self.period(),
            |id| snapshot.get(id).is_some(),
            album::local_day,
            today,
        ));
        self.refresh_album_shown();
    }

    fn derive_journal(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.clone() else {
            return;
        };
        let (snapshot, user) = Self::library_data(cx);
        self.recompute_journal(&history, &snapshot, &user, Self::today(), cx);
        cx.notify();
    }

    fn derive_album(&mut self, cx: &mut Context<Self>) {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        self.recompute_album(&snapshot, Self::today());
        cx.notify();
    }

    pub(super) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.lightbox = None;
        cx.notify();
    }

    fn step_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ix = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(Tab::ALL.len() as isize) as usize;
        if let Some(&tab) = Tab::ALL.get(next) {
            self.set_tab(tab, cx);
        }
    }

    pub(super) fn focus_period(
        &mut self,
        span: Span,
        period: Period,
        heatmap: bool,
        cx: &mut Context<Self>,
    ) {
        let picked = (!period.is_current(Self::today())).then_some(period);
        self.apply_span(span, picked, heatmap, cx);
    }

    fn apply_span(
        &mut self,
        span: Span,
        picked: Option<Period>,
        heatmap: bool,
        cx: &mut Context<Self>,
    ) {
        self.span = span;
        self.picked = picked;
        self.overview_highlight = None;
        self.overview_heatmap = heatmap;
        self.album_media = AlbumMediaFilter::All;
        self.lightbox = None;
        self.derive(cx);
    }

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
        self.apply_span(span, None, span == Span::Year, cx);
    }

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
                    .is_some_and(|(b, f)| b.end(today) > f);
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
    #[cfg(test)]
    pub(crate) fn open_game_sheet_for_test(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_game_sheet(id, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn memories_mode_is_journal(&self) -> bool {
        self.memories_mode == MemoriesMode::Journal
    }

    #[cfg(test)]
    pub(crate) fn cached_heatmap_year(&self) -> Option<i32> {
        self.overview_heatmap_data.as_ref().map(|hm| hm.year)
    }

    #[cfg(test)]
    pub(crate) fn cached_heatmap_ptr(&self) -> Option<usize> {
        self.overview_heatmap_data
            .as_ref()
            .map(|hm| Arc::as_ptr(hm) as usize)
    }
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus, window, cx);
        let header = self.render_hub_header(cx);
        let content = if self.history.is_none() {
            hero::centered(Spinner::new())
        } else if self.is_blank(cx) {
            hero::centered(
                div().p_6().child(
                    EmptyState::new(IconName::ChartColumn, t("library.stats.empty.title"))
                        .description(t("library.stats.empty.description")),
                ),
            )
        } else {
            match self.tab {
                Tab::Journeys | Tab::Memories => {
                    let inner = match (self.tab, self.memories_mode) {
                        (Tab::Journeys, _) => self.render_journeys(window, cx),
                        (_, MemoriesMode::Captures) => self.render_memories_captures(window, cx),
                        (_, MemoriesMode::Journal) => self.render_memories_journal(window, cx),
                    };
                    div().flex_1().min_h_0().child(inner).into_any_element()
                }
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

pub(super) fn spawn_load<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    fut: impl std::future::Future<Output = T> + Send + 'static,
    apply: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    let task = irori_ui::state::run_infallible(cx, fut);
    cx.spawn(async move |this, cx| {
        if let Some(val) = task.await {
            let _ = this.update(cx, |this, cx| apply(this, val, cx));
        }
    })
    .detach();
}

pub(super) fn spawn_blocking_load<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    work: impl FnOnce(irori_services::Backend) -> T + Send + 'static,
    apply: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    let b = backend(cx);
    spawn_load(
        cx,
        async move {
            let b2 = b.clone();
            b.spawn_blocking(move || work(b2)).await.ok()
        },
        move |this, val, cx| {
            if let Some(val) = val {
                apply(this, val, cx);
            }
        },
    );
}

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

fn copy_priority<'a>(
    id: &GameId,
    user: &'a UserData,
    history: &History,
) -> (u8, &'a str, u64, Option<NaiveDate>) {
    let key = id.key();
    let status_since = user.play_status.get(&key).map(|r| r.since.as_str());
    let minutes = user.playtime.get(&key).map_or(0, |r| r.total_minutes);
    (
        u8::from(status_since.is_some()),
        status_since.unwrap_or(""),
        minutes,
        history.last_session.get(id).copied(),
    )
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
