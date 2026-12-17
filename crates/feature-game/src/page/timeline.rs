//! Play history of the game, from `sessions.jsonl` and the achievements it
//! unlocked (the unlock history `irori_services::achievements` keeps). The
//! timeline shows one row per day played (newest first) on a rail: the date
//! with the session count or start time under it, the time played, the
//! achievements unlocked, the longest day and failed starts marked, a quiet
//! line where the game rested for a while, and where it all began at the
//! bottom. A day with unlocks but no session Irori saw (played before
//! Irori, or elsewhere) shows its unlocks alone. Hovering or focusing a day
//! lists its sessions' times and its unlocks. The sessions view lists every
//! session on its own, and the journal view the user's notes per day (see
//! [`super::journal`]).
//!
//! Rows are virtualized, so years of history cost what fits in the panel.
//! The list is one Tab stop; the arrow keys, Home and End move between days,
//! which is also how a controller reaches it.

mod render;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike as _, Local, NaiveDate, NaiveDateTime, NaiveTime, Timelike as _};
use gpui_kit::component::VirtualListScrollHandle;
use gpui_kit::{
    Context, FocusHandle, KeyDownEvent, Pixels, ScrollStrategy, SharedString, Size, Window, px,
    size,
};
use irori_services::JournalEntry;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::GamePage;
use super::journal::{JournalFilter, JournalRow};
use crate::load::{Load, calendar_date};

/// Height of a day row, in rem.
const DAY_ROW_REM: f32 = 3.5;
/// Height of a "days without playing" row, in rem.
const REST_ROW_REM: f32 = 2.0;
/// Height of the "first played" row closing the timeline, in rem.
const START_ROW_REM: f32 = 2.5;
/// Height of a row of the sessions view, in rem.
const SESSION_ROW_REM: f32 = 2.5;
/// Days without play shown as their own line; shorter breaks pass unremarked.
const MIN_REST_DAYS: i64 = 3;

/// One session as the timeline needs it: local start, length, failed start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub start: NaiveDateTime,
    pub seconds: u64,
    pub crashed: bool,
}

/// One day the game was played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlayDay {
    pub day: NaiveDate,
    pub seconds: u64,
    /// Sessions that ran, not counting failed starts.
    pub sessions: u32,
    pub crashes: u32,
    /// The day with the most play, when there are several days.
    pub longest: bool,
    /// The day's sessions, earliest first.
    pub spans: Vec<Span>,
    /// The names of the achievements unlocked that day, earliest first.
    pub unlocks: Vec<String>,
}

/// A line of the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TimelineRow {
    Day(PlayDay),
    /// Whole days without play between two rows.
    Rest(i64),
    /// The first day the game was played, closing the timeline.
    Start(NaiveDate),
}

impl TimelineRow {
    /// Height of the row, in rem.
    fn rem(&self) -> f32 {
        match self {
            TimelineRow::Day(_) => DAY_ROW_REM,
            TimelineRow::Rest(_) => REST_ROW_REM,
            TimelineRow::Start(_) => START_ROW_REM,
        }
    }
}

/// The game's play history, ready to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Timeline {
    pub rows: Vec<TimelineRow>,
    /// Every session, newest first, for the sessions view.
    pub sessions: Vec<Span>,
    /// Sessions that ran, not counting failed starts.
    pub played: u32,
    /// The first day a session in the history was on.
    pub since: Option<NaiveDate>,
}

/// Group `spans` (in any order) into days, newest first. `first_played` is
/// the first play the playtime record knows of, which may predate the
/// history; the timeline closes on the earlier of the two.
#[cfg(test)]
pub(crate) fn build(spans: &[Span], first_played: Option<NaiveDate>) -> Timeline {
    build_with(spans, first_played, &[])
}

/// [`build`], with the achievements unlocked at local times (`unlocks`, in
/// any order) on their days; a day with unlocks but no session gets a row
/// of its own, and the timeline closes no later than the first unlock.
pub(crate) fn build_with(
    spans: &[Span],
    first_played: Option<NaiveDate>,
    unlocks: &[(NaiveDateTime, String)],
) -> Timeline {
    let mut sessions = spans.to_vec();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.start));
    let mut days: Vec<PlayDay> = Vec::new();
    for s in &sessions {
        let day = s.start.date();
        if days.last().is_none_or(|d| d.day != day) {
            days.push(PlayDay {
                day,
                seconds: 0,
                sessions: 0,
                crashes: 0,
                longest: false,
                spans: Vec::new(),
                unlocks: Vec::new(),
            });
        }
        if let Some(d) = days.last_mut() {
            d.seconds += s.seconds;
            if s.crashed {
                d.crashes += 1;
            } else {
                d.sessions += 1;
            }
            d.spans.insert(0, *s);
        }
    }
    if days.len() > 1
        && let Some(most) = days.iter().map(|d| d.seconds).max().filter(|m| *m > 0)
        && let Some(d) = days.iter_mut().find(|d| d.seconds == most)
    {
        d.longest = true;
    }
    let since = days.last().map(|d| d.day);
    let mut unlocks = unlocks.to_vec();
    unlocks.sort_by_key(|(at, _)| *at);
    for (at, name) in unlocks {
        let day = at.date();
        match days.iter_mut().find(|d| d.day == day) {
            Some(d) => d.unlocks.push(name),
            None => days.push(PlayDay {
                day,
                seconds: 0,
                sessions: 0,
                crashes: 0,
                longest: false,
                spans: Vec::new(),
                unlocks: vec![name],
            }),
        }
    }
    days.sort_by_key(|d| std::cmp::Reverse(d.day));
    let mut rows = Vec::with_capacity(days.len() * 2 + 1);
    for (ix, d) in days.iter().enumerate() {
        rows.push(TimelineRow::Day(d.clone()));
        if let Some(older) = days.get(ix + 1) {
            let rest = (d.day - older.day).num_days() - 1;
            if rest >= MIN_REST_DAYS {
                rows.push(TimelineRow::Rest(rest));
            }
        }
    }
    let start = [days.last().map(|d| d.day), first_played]
        .into_iter()
        .flatten()
        .min();
    if let Some(start) = start.filter(|_| !rows.is_empty()) {
        rows.push(TimelineRow::Start(start));
    }
    Timeline {
        played: days.iter().map(|d| d.sessions).sum(),
        since,
        sessions,
        rows,
    }
}

/// Which list the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TimelineMode {
    /// One row per day.
    #[default]
    Days,
    /// One row per session.
    Sessions,
    /// The journal: each day's notes.
    Journal,
}

/// The play history panel's state: the data, the measured rows, the row the
/// keyboard or pointer is on, and the list's focus and scroll.
pub(crate) struct TimelineView {
    pub data: Load<Arc<Timeline>>,
    mode: TimelineMode,
    /// What the sizes were measured for: the timeline, the mode, the rem
    /// size and, in the journal, the user data the notes come from and the
    /// filter.
    key: Option<(usize, TimelineMode, Pixels, usize, JournalFilter)>,
    sizes: Rc<Vec<Size<Pixels>>>,
    /// The journal's rows, rebuilt with the sizes.
    pub(super) journal: Rc<Vec<JournalRow>>,
    /// Which notes the journal shows; its query comes from the page's
    /// search field.
    pub(super) filter: JournalFilter,
    /// The row shown highlighted, with its session times for a day.
    pub(super) active: Option<usize>,
    focus: Option<FocusHandle>,
    scroll: VirtualListScrollHandle,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self {
            data: Load::Idle,
            mode: TimelineMode::Days,
            key: None,
            sizes: Rc::default(),
            journal: Rc::default(),
            filter: JournalFilter::default(),
            active: None,
            focus: None,
            scroll: VirtualListScrollHandle::new(),
        }
    }
}

impl TimelineView {
    fn sync(
        &mut self,
        timeline: &Arc<Timeline>,
        notes: Option<&BTreeMap<NaiveDate, Vec<JournalEntry>>>,
        user: usize,
        rem: Pixels,
    ) {
        let journal = self.mode == TimelineMode::Journal;
        let user = if journal { user } else { 0 };
        let filter = if journal {
            self.filter.clone()
        } else {
            JournalFilter::default()
        };
        let key = (Arc::as_ptr(timeline) as usize, self.mode, rem, user, filter);
        if self.key.as_ref() == Some(&key) {
            return;
        }
        if journal {
            let today = Local::now().date_naive();
            self.journal = Rc::new(super::journal::rows(timeline, notes, today, &key.4));
        }
        let heights: Vec<f32> = match self.mode {
            TimelineMode::Days => timeline.rows.iter().map(TimelineRow::rem).collect(),
            TimelineMode::Sessions => vec![SESSION_ROW_REM; timeline.sessions.len()],
            TimelineMode::Journal => self.journal.iter().map(JournalRow::rem).collect(),
        };
        self.sizes = Rc::new(heights.iter().map(|h| size(px(0.), rem * *h)).collect());
        self.key = Some(key);
        self.active = None;
    }

    fn height_rem(&self, timeline: &Timeline) -> f32 {
        match self.mode {
            TimelineMode::Days => timeline.rows.iter().map(TimelineRow::rem).sum(),
            TimelineMode::Sessions => SESSION_ROW_REM * timeline.sessions.len() as f32,
            TimelineMode::Journal => self.journal.iter().map(JournalRow::rem).sum(),
        }
    }
}

/// Whether the panel shows its list: the journal always has today (or what
/// its search found), the other views only a game with a history.
fn list_shown(mode: TimelineMode, has_rows: bool) -> bool {
    has_rows || mode == TimelineMode::Journal
}

/// The next day row from `from` in `step`'s direction (staying put at the
/// end), or the first or last day row without a current one.
fn next_day(rows: &[TimelineRow], from: Option<usize>, step: isize) -> Option<usize> {
    let is_day = |ix: &usize| matches!(rows.get(*ix), Some(TimelineRow::Day(_)));
    match from {
        None if step > 0 => (0..rows.len()).find(is_day),
        None => (0..rows.len()).rev().find(is_day),
        Some(ix) if step > 0 => (ix + 1..rows.len()).find(is_day).or(Some(ix)),
        Some(ix) => (0..ix).rev().find(is_day).or(Some(ix)),
    }
}

/// "45 min", "2 h 5 min"; "< 1 min" for a session cut short.
pub(super) fn duration(seconds: u64) -> SharedString {
    crate::i18n::playtime_label(seconds / 60, true)
}

/// `one` for a count of one, else `other`, with the count filled in.
fn plural(count: i64, one: &str, other: &str) -> SharedString {
    let key = if count == 1 { one } else { other };
    t_args(key, &[("count", &count.to_string())])
}

/// A time of day as the interface language writes it ("11:51 PM", "23:51").
fn clock(time: NaiveTime) -> String {
    let (hour, minute) = (time.hour(), time.minute());
    if t("game.time.clock").as_ref() == "12" {
        let h12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        let text = format!("{h12}:{minute:02}");
        let key = if hour < 12 {
            "game.time.am"
        } else {
            "game.time.pm"
        };
        t_args(key, &[("time", &text)]).to_string()
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// A day relative to `today`: "Today", "Yesterday", "Oct 11", "Oct 11, 2024".
pub(super) fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => t("game.date.today").to_string(),
        1 => t("game.date.yesterday").to_string(),
        _ => calendar_date(day, day.year() != today.year()),
    }
}

/// What marks a row on the rail.
#[derive(Debug, Clone, Copy)]
pub(super) enum Dot {
    /// The most recent day.
    Latest,
    Day,
    /// The first day played: a ring.
    Start,
}

impl GamePage {
    /// Read the history off the UI thread and rebuild the timeline.
    pub(super) fn load_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let key = self.id.key();
        let first_played = models(cx)
            .library
            .read(cx)
            .user
            .playtime
            .get(&key)
            .and_then(|r| r.first_played.as_deref())
            .and_then(|f| chrono::DateTime::parse_from_rfc3339(f).ok())
            .map(|f| f.with_timezone(&Local).date_naive());
        if self.timeline.data.ready().is_none() {
            self.timeline.data = Load::Loading;
        }
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            let unlocks: Vec<(NaiveDateTime, String)> = b
                .achievement_history(&id)
                .await
                .into_iter()
                .filter_map(|u| {
                    let at = chrono::DateTime::parse_from_rfc3339(&u.at).ok()?;
                    Some((at.with_timezone(&Local).naive_local(), u.name))
                })
                .collect();
            let reader = b.clone();
            let job = b.spawn_blocking(move || {
                let spans: Vec<Span> = reader
                    .sessions()
                    .into_iter()
                    .filter(|s| s.game == key)
                    .filter_map(|s| {
                        let started = chrono::DateTime::parse_from_rfc3339(&s.started).ok()?;
                        Some(Span {
                            start: started.with_timezone(&Local).naive_local(),
                            seconds: s.seconds,
                            crashed: s.crashed,
                        })
                    })
                    .collect();
                build_with(&spans, first_played, &unlocks)
            });
            Ok(job.await?)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.timeline.data = Load::from_result(result.map(Arc::new));
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether the session that ended last was this game's, so the history
    /// has a new entry.
    pub(super) fn played_last(&self, cx: &Context<Self>) -> bool {
        models(cx)
            .sessions
            .read(cx)
            .exited
            .back()
            .is_some_and(|e| e.id == self.id)
    }

    /// Up, Down, Home and End move between rows (days, in the timeline); the
    /// list keeps the row in view. In the journal, Enter opens the note (or
    /// writes a new one of the day).
    pub(super) fn on_timeline_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.timeline.data.ready().map(Arc::clone) else {
            return;
        };
        let count = match self.timeline.mode {
            TimelineMode::Days => timeline.rows.len(),
            TimelineMode::Sessions => timeline.sessions.len(),
            TimelineMode::Journal => self.timeline.journal.len(),
        };
        let current = self.timeline.active;
        let last = count.saturating_sub(1);
        let next = match (self.timeline.mode, event.keystroke.key.as_str()) {
            (TimelineMode::Days, "down") => next_day(&timeline.rows, current, 1),
            (TimelineMode::Days, "up") => next_day(&timeline.rows, current, -1),
            (TimelineMode::Days, "home") => next_day(&timeline.rows, None, 1),
            (TimelineMode::Days, "end") => next_day(&timeline.rows, None, -1),
            (TimelineMode::Sessions | TimelineMode::Journal, "down") => {
                Some(current.map_or(0, |ix| (ix + 1).min(last)))
            }
            (TimelineMode::Sessions | TimelineMode::Journal, "up") => {
                Some(current.map_or(0, |ix| ix.saturating_sub(1)))
            }
            (TimelineMode::Sessions | TimelineMode::Journal, "home") => Some(0),
            (TimelineMode::Sessions | TimelineMode::Journal, "end") => Some(last),
            (TimelineMode::Journal, "enter") => {
                cx.stop_propagation();
                if let Some(ix) = current {
                    self.open_journal_row(ix, window, cx);
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(ix) = next.filter(|ix| *ix < count) {
            self.timeline.active = Some(ix);
            self.timeline
                .scroll
                .scroll_to_item(ix, ScrollStrategy::Center);
            cx.notify();
        }
    }
}
