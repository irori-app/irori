//! Full-window Year in review stories, keyboard/click navigation, opt-in
//! auto-advance progress bar, interactive guess state, and story chrome.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, relative, rems,
};
use irori_core::GameId;
use irori_services::{AchievementIndex, LibrarySnapshot, ScreenshotIndex};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{BackdropInk, CapsuleBtn, EmptyState};
use irori_ui::i18n::t;
use irori_ui::style::visible_size;
use irori_ui::{Route, backend, models, nav};

use super::card::CardLayout;
use super::compute::{self, Timed, YearReview};
use super::export::{FullInput, compute_full, local_time, story_art};
use super::motion::{reduced, zoom_backdrop};
use super::primitives::{StoryCtx, accent};
use super::{Story, stories};
use crate::stats::hero::{abs_fill, centered, flex_center};
use crate::stats::model::History;
use crate::stats::{model, spawn_load};

pub const YEAR_REVIEW_CONTEXT: &str = "YearReview";
const COMPACT_HEIGHT_REM: f32 = 38.0;
const COMPACT_WIDTH_REM: f32 = 58.0;

struct Loaded {
    sessions: Arc<Vec<Timed>>,
    history: Arc<History>,
    achievements: Arc<AchievementIndex>,
    screenshots: Arc<ScreenshotIndex>,
    /// Years with play, newest first.
    years: Vec<i32>,
}

pub struct YearReviewView {
    focus: FocusHandle,
    requested: Option<i32>,
    loaded: Option<Loaded>,
    review: Option<Arc<YearReview>>,
    pub(super) stories: Vec<Story>,
    pub(super) index: usize,
    pub(super) slide_key: u64,
    prev_art: Option<String>,
    pub(super) guess_picks: Vec<GameId>,
    pub(super) guess_revealed: bool,
    pub(super) card_layout: CardLayout,
    pub(super) saving: bool,
    pub(super) copying: bool,
    pub(super) auto_play: bool,
    auto_hovered: bool,
    window_active: bool,
    pub(super) auto_started: Option<Instant>,
    pub(super) auto_elapsed: Duration,
    pub(super) auto_gen: u64,
    _auto_task: Option<Task<()>>,
    images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl YearReviewView {
    pub fn new(year: Option<i32>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let focus = cx.focus_handle();
        let handle = focus.clone();
        window.defer(cx, move |window, cx| handle.focus(window, cx));
        let store = art_store(cx);
        let mut view = Self {
            focus,
            requested: year,
            loaded: None,
            review: None,
            stories: Vec::new(),
            index: 0,
            slide_key: 1,
            prev_art: None,
            guess_picks: Vec::new(),
            guess_revealed: false,
            card_layout: CardLayout::Portrait4x5,
            saving: false,
            copying: false,
            auto_play: false,
            auto_hovered: false,
            window_active: true,
            auto_started: None,
            auto_elapsed: Duration::ZERO,
            auto_gen: 0,
            _auto_task: None,
            images: LruImageCache::new(32, cx),
            _subscriptions: vec![
                cx.observe(&store, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |this, window, cx| {
                    this.window_active = window.is_window_active();
                    this.sync_auto_advance(cx);
                    cx.notify();
                }),
            ],
        };
        view.load(cx);
        view
    }

    pub(super) fn review_clone(&self) -> Option<Arc<YearReview>> {
        self.review.clone()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (snapshot, _) = crate::stats::StatsView::library_data(cx);
        let (requested, today) = (self.requested, Local::now().date_naive());
        let b = backend(cx);
        spawn_load(
            cx,
            async move {
                let achievements = b.achievement_index().await;
                let b2 = b.clone();
                let ach_clone = achievements.clone();
                b.spawn_blocking(move || {
                    let user = b2.userdata.snapshot();
                    let raw = b2.visible_sessions();
                    let history = Arc::new(History::new(raw.clone(), model::local_start));
                    let sessions = Arc::new(compute::timed(raw, local_time));
                    let screenshots = Arc::new(b2.screenshots());
                    let years = compute::years(&sessions);
                    let year = requested
                        .filter(|y| years.contains(y))
                        .or_else(|| compute::default_year(today, &years));
                    let review = year.map(|y| {
                        Arc::new(compute_full(&FullInput {
                            sessions: &sessions,
                            history: &history,
                            year: y,
                            user: &user,
                            snapshot: &snapshot,
                            achievements: &ach_clone,
                            screenshots: &screenshots,
                            today,
                        }))
                    });
                    (
                        Loaded {
                            sessions,
                            history,
                            achievements: ach_clone,
                            screenshots,
                            years,
                        },
                        review,
                    )
                })
                .await
                .ok()
            },
            |this, maybe, cx| {
                if let Some((loaded, review)) = maybe {
                    this.loaded = Some(loaded);
                    this.show(review, cx);
                }
            },
        );
    }

    pub(super) fn pick_year(&mut self, year: i32, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let (sessions, history, achievements, screenshots) = (
            loaded.sessions.clone(),
            loaded.history.clone(),
            loaded.achievements.clone(),
            loaded.screenshots.clone(),
        );
        let (snapshot, _) = crate::stats::StatsView::library_data(cx);
        let today = Local::now().date_naive();
        self.pause_auto_by_interaction(cx);
        let b = backend(cx);
        spawn_load(
            cx,
            async move {
                let b2 = b.clone();
                b.spawn_blocking(move || {
                    let user = b2.userdata.snapshot();
                    Arc::new(compute_full(&FullInput {
                        sessions: &sessions,
                        history: &history,
                        year,
                        user: &user,
                        snapshot: &snapshot,
                        achievements: &achievements,
                        screenshots: &screenshots,
                        today,
                    }))
                })
                .await
                .ok()
            },
            |this, review, cx| {
                if let Some(review) = review {
                    this.show(Some(review), cx);
                }
            },
        );
    }

    fn show(&mut self, review: Option<Arc<YearReview>>, cx: &mut Context<Self>) {
        self.prev_art = None;
        self.stories = review.as_deref().map(stories).unwrap_or_default();
        self.review = review;
        self.index = 0;
        self.slide_key = self.slide_key.wrapping_add(1);
        self.guess_picks.clear();
        self.guess_revealed = false;
        self.reset_auto_progress();
        self.sync_auto_advance(cx);
        cx.notify();
    }

    pub(super) fn year(&self) -> Option<i32> {
        self.review.as_ref().map(|r| r.year)
    }

    pub(super) fn has_multiple_years(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.years.len() > 1)
    }

    fn current_art(&self, snapshot: &LibrarySnapshot) -> Option<String> {
        let story = self.stories.get(self.index).copied()?;
        let (review, loaded) = (self.review.as_ref()?, self.loaded.as_ref()?);
        story_art(story, review, &loaded.sessions)
            .and_then(|id| snapshot.get(&id))
            .and_then(|g| g.hero_art())
            .map(str::to_owned)
    }

    pub(super) fn neighbour_year(&self, by: i32) -> Option<i32> {
        let (years, year) = (&self.loaded.as_ref()?.years, self.year()?);
        let ix = years.iter().position(|y| *y == year)?;
        if by < 0 {
            years.get(ix + 1).copied()
        } else {
            ix.checked_sub(1).and_then(|i| years.get(i).copied())
        }
    }

    fn transition_to(&mut self, next: usize, cx: &mut Context<Self>) {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let clamped = next.min(self.stories.len().saturating_sub(1));
        if clamped == self.index {
            return;
        }
        self.prev_art = self.current_art(&snapshot);
        self.index = clamped;
        self.slide_key = self.slide_key.wrapping_add(1);
        if clamped + 1 >= self.stories.len() {
            self.auto_play = false;
        }
        self.reset_auto_progress();
        self.sync_auto_advance(cx);
        cx.notify();
    }

    pub(super) fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.stories.is_empty() {
            return;
        }
        self.pause_auto_by_interaction(cx);
        let next = self
            .index
            .saturating_add_signed(by)
            .min(self.stories.len() - 1);
        self.transition_to(next, cx);
        self.focus.focus(window, cx);
    }

    pub(super) fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.pause_auto_by_interaction(cx);
        self.transition_to(index, cx);
    }

    pub(super) fn toggle_guess(&mut self, id: GameId, cx: &mut Context<Self>) {
        if self.guess_revealed {
            return;
        }
        self.pause_auto_by_interaction(cx);
        if let Some(pos) = self.guess_picks.iter().position(|g| *g == id) {
            self.guess_picks.remove(pos);
        } else if self.guess_picks.len() < 3 {
            self.guess_picks.push(id);
        }
        cx.notify();
    }

    pub(super) fn reveal_guess(&mut self, cx: &mut Context<Self>) {
        self.pause_auto_by_interaction(cx);
        self.guess_revealed = true;
        cx.notify();
    }

    pub(super) fn set_card_layout(&mut self, layout: CardLayout, cx: &mut Context<Self>) {
        self.pause_auto_by_interaction(cx);
        if self.card_layout != layout {
            self.card_layout = layout;
            cx.notify();
        }
    }

    pub(super) fn toggle_auto_play(&mut self, cx: &mut Context<Self>) {
        if reduced(cx) || self.stories.len() <= 1 {
            self.auto_play = false;
            self.sync_auto_advance(cx);
            cx.notify();
            return;
        }
        self.auto_play = !self.auto_play;
        if self.auto_play {
            self.window_active = true;
        }
        if self.auto_play && self.index + 1 >= self.stories.len() {
            self.transition_to(0, cx);
        } else {
            self.sync_auto_advance(cx);
            cx.notify();
        }
    }

    pub(super) fn pause_auto_by_interaction(&mut self, cx: &mut Context<Self>) {
        if self.auto_play {
            self.auto_play = false;
            self.sync_auto_advance(cx);
        }
    }

    fn reset_auto_progress(&mut self) {
        self.auto_elapsed = Duration::ZERO;
        self.auto_started = None;
        self._auto_task = None;
    }

    pub(super) fn current_story_duration(&self) -> Duration {
        let ms = self
            .stories
            .get(self.index)
            .map_or(7_500, |s| s.auto_advance_ms());
        Duration::from_millis(ms)
    }

    fn current_story_blocks_auto(&self) -> bool {
        let Some(&story) = self.stories.get(self.index) else {
            return true;
        };
        if story == Story::GuessTop3 {
            !self.guess_revealed
        } else {
            story.pauses_auto_advance()
        }
    }

    pub(super) fn can_auto_run(&self, cx: &App) -> bool {
        self.auto_play
            && !reduced(cx)
            && !self.auto_hovered
            && self.window_active
            && self.loaded.is_some()
            && self.index + 1 < self.stories.len()
            && !self.current_story_blocks_auto()
    }

    fn sync_auto_advance(&mut self, cx: &mut Context<Self>) {
        if !self.can_auto_run(cx) {
            if let Some(started) = self.auto_started.take() {
                self.auto_elapsed = self.auto_elapsed.saturating_add(started.elapsed());
            }
            self._auto_task = None;
            return;
        }
        if self._auto_task.is_some() {
            return;
        }
        let total = self.current_story_duration();
        let remaining = total.saturating_sub(self.auto_elapsed);
        if remaining.is_zero() {
            self.advance_from_auto(cx);
            return;
        }
        self.auto_started = Some(Instant::now());
        self.auto_gen = self.auto_gen.wrapping_add(1);
        let token = self.auto_gen;
        self._auto_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            this.update(cx, |this, cx| {
                if this.auto_gen == token && this.can_auto_run(cx) {
                    this.advance_from_auto(cx);
                }
            })
            .ok();
        }));
    }

    fn advance_from_auto(&mut self, cx: &mut Context<Self>) {
        if self.index + 1 < self.stories.len() {
            self.transition_to(self.index + 1, cx);
        } else {
            self.auto_play = false;
            self.reset_auto_progress();
            cx.notify();
        }
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.auto_play = false;
        self.reset_auto_progress();
        if nav::navigator(cx).read(cx).can_go_back() {
            nav::go_back(cx);
        } else {
            nav::navigate(Route::Stats, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let on_page = self.focus.is_focused(window);
        match event.keystroke.key.as_str() {
            "left" | "pageup" => self.step(-1, window, cx),
            "right" | "pagedown" => self.step(1, window, cx),
            "space" | "enter" if on_page => self.step(1, window, cx),
            "p" => self.toggle_auto_play(cx),
            "home" => self.go_to(0, cx),
            "end" => self.go_to(usize::MAX, cx),
            "escape" => self.close(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_story(
        &mut self,
        story: Story,
        review: &YearReview,
        snapshot: &LibrarySnapshot,
        ink: BackdropInk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let vis = visible_size(window);
        let rem = window.rem_size();
        let compact = vis.height < rem * COMPACT_HEIGHT_REM || vis.width < rem * COMPACT_WIDTH_REM;
        let c = StoryCtx {
            r: review,
            snapshot,
            primary: accent(ink, cx),
            ink,
            slide_key: self.slide_key,
            compact,
        };
        let content = match story {
            Story::Intro => self.story_intro(c, cx),
            Story::Numbers => self.story_numbers(c, cx),
            Story::Comparisons => self.story_comparisons(c, cx),
            Story::GuessTop3 => self.story_guess_top3(c, cx),
            Story::TopGame => self.story_top_game(c, cx),
            Story::TopGames => self.story_top_games(c, cx),
            Story::Genres => self.story_genres(c, cx),
            Story::Months => self.story_months(c, cx),
            Story::Rhythm => self.story_rhythm(c, cx),
            Story::Heatmap => self.story_heatmap(c, cx),
            Story::Records => self.story_records(c, cx),
            Story::LongestSessions => self.story_longest_sessions(c, cx),
            Story::LongestBreak => self.story_longest_break(c, cx),
            Story::Comebacks => self.story_comebacks(c, cx),
            Story::NewAndBeaten => self.story_new_and_beaten(c, cx),
            Story::Goal => self.story_goal(c, cx),
            Story::Achievements => self.story_achievements(c, window, cx),
            Story::Captures => self.story_captures(c, window, cx),
            Story::Stores => self.story_stores(c, cx),
            Story::Badges => self.story_badges(c, cx),
            Story::Summary => self.story_summary(c, cx),
        };
        div()
            .id("year-story-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                flex_center().w_full().min_h_full().py_2().child(
                    div()
                        .id("year-story-content")
                        .w_full()
                        .max_w(rems(62.))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            this.auto_hovered = *hovered;
                            if this.auto_play {
                                this.sync_auto_advance(cx);
                                cx.notify();
                            }
                        }))
                        .child(content),
                ),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    #[cfg(test)]
    pub(crate) fn story_count(&self) -> usize {
        self.stories.len()
    }

    #[cfg(test)]
    pub(crate) fn current_index(&self) -> usize {
        self.index
    }

    #[cfg(test)]
    pub(crate) fn active_year(&self) -> Option<i32> {
        self.year()
    }

    #[cfg(test)]
    pub(crate) fn stories_list(&self) -> &[Story] {
        &self.stories
    }

    #[cfg(test)]
    pub(crate) fn is_guess_revealed(&self) -> bool {
        self.guess_revealed
    }

    #[cfg(test)]
    pub(crate) fn selected_card_layout(&self) -> CardLayout {
        self.card_layout
    }

    #[cfg(test)]
    pub(crate) fn is_auto_playing(&self) -> bool {
        self.auto_play && self._auto_task.is_some()
    }

    #[cfg(test)]
    pub(crate) fn toggle_auto_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_auto_play(cx);
    }

    #[cfg(test)]
    pub(crate) fn set_story_index_for_test(&mut self, index: usize, cx: &mut Context<Self>) {
        self.go_to(index, cx);
    }

    #[cfg(test)]
    pub(crate) fn set_window_active_for_test(&mut self, active: bool, cx: &mut Context<Self>) {
        self.window_active = active;
        self.sync_auto_advance(cx);
    }
}

impl Render for YearReviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let story = self.stories.get(self.index).copied();
        let art = self.current_art(&snapshot);
        let ink = BackdropInk::of(art.as_deref(), cx);
        let body = match (&self.loaded, self.review.clone(), story) {
            (None, _, _) => centered(Spinner::new().large()),
            (Some(_), Some(review), Some(story)) => {
                let content = self.render_story(story, &review, &snapshot, ink, window, cx);
                let wrap = div().size_full().child(content);
                if reduced(cx) {
                    wrap.into_any_element()
                } else {
                    irori_ui::motion::fade_in(
                        SharedString::from(format!(
                            "year-story-{}-{}",
                            review.year, self.slide_key
                        )),
                        wrap,
                    )
                }
            }
            _ => {
                let mut close_btn =
                    CapsuleBtn::outline("year-empty-close", t("library.year.close"));
                close_btn.size = gpui_kit::component::Size::Medium;
                close_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| this.close(cx))));
                centered(
                    v_flex()
                        .items_center()
                        .gap_4()
                        .child(
                            EmptyState::new(IconName::Sparkles, t("library.year.empty.title"))
                                .description(t("library.year.empty.description")),
                        )
                        .child(close_btn),
                )
            }
        };
        let zone =
            |id: &'static str, left: bool, frac: f32, step: isize, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .absolute()
                    .top_0()
                    .map(|d| if left { d.left_0() } else { d.right_0() })
                    .h_full()
                    .w(relative(frac))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.step(step, window, cx)))
            };
        div()
            .image_cache(self.images.clone())
            .id("year-review")
            .key_context(YEAR_REVIEW_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_key(event, window, cx)
                }),
            )
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(ink.text)
            .child(zoom_backdrop(
                art,
                self.prev_art.clone(),
                self.slide_key,
                &self.images,
                cx,
            ))
            .when(!self.stories.is_empty(), |d| {
                d.child(zone("year-zone-back", true, 0.25, -1, cx))
                    .child(zone("year-zone-next", false, 0.75, 1, cx))
            })
            .child(
                abs_fill()
                    .flex()
                    .flex_col()
                    .child(self.render_top(ink, cx))
                    .child(v_flex().flex_1().min_h_0().px_10().py_2().child(body))
                    .child(self.render_bottom(ink, cx)),
            )
    }
}
