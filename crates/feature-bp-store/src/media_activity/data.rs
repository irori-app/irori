//! Pure data types and aggregation helpers for Big Picture's native 10-foot
//! Media & Activity hub (`Overlay::MediaActivity`).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone as _};
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::{GameId, GameInfo};
use irori_services::{
    AchievementIndex, AchievementTotals, CategoryIndex, CategoryRef, LibrarySnapshot, PlayStatus,
    Screenshot, ScreenshotIndex, Session, Unlock, UserData,
};
use irori_ui::i18n::t;

use irori_ui_bigpicture::row_helpers::{cycle_slice, slice_index};

fn title_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MediaActivityTab {
    #[default]
    Activity,
    Media,
    Achievements,
    JournalBacklog,
}

impl MediaActivityTab {
    pub const ALL: [Self; 4] = [
        Self::Activity,
        Self::Media,
        Self::Achievements,
        Self::JournalBacklog,
    ];

    pub fn step(self, delta: isize) -> Self {
        cycle_slice(&Self::ALL, self, delta)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Activity => "bigpicture.activity.tab.activity",
            Self::Media => "bigpicture.activity.tab.media",
            Self::Achievements => "bigpicture.activity.tab.achievements",
            Self::JournalBacklog => "bigpicture.activity.tab.journal",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Activity => IconName::ChartColumn,
            Self::Media => IconName::Camera,
            Self::Achievements => IconName::Trophy,
            Self::JournalBacklog => IconName::NotebookPen,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ActivityPeriod {
    Week,
    #[default]
    Month,
    Year,
    AllTime,
}

impl ActivityPeriod {
    pub const ALL: [Self; 4] = [Self::Week, Self::Month, Self::Year, Self::AllTime];

    pub fn next(self) -> Self {
        cycle_slice(&Self::ALL, self, 1)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Week => "bigpicture.activity.period.week",
            Self::Month => "bigpicture.activity.period.month",
            Self::Year => "bigpicture.activity.period.year",
            Self::AllTime => "bigpicture.activity.period.all",
        })
    }

    fn cutoff_day(self, today: NaiveDate) -> Option<NaiveDate> {
        let days = match self {
            Self::Week => 6,
            Self::Month => 29,
            Self::Year => 364,
            Self::AllTime => return None,
        };
        Some(today - Duration::days(days))
    }
}

/// Which slice of the library the Activity tab summarizes (`Y` cycles).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ActivityScope {
    #[default]
    Installed,
    All,
    Collection(CategoryRef, SharedString),
}

impl ActivityScope {
    pub fn label(&self) -> SharedString {
        match self {
            Self::Installed => t("bigpicture.shelf.installed"),
            Self::All => t("bigpicture.show.all"),
            Self::Collection(_, name) => name.clone(),
        }
    }
}

/// Ordered list of Activity scopes: Installed, All games, then each non-empty
/// user collection (manual and smart, in user order).
pub(crate) fn activity_scopes(
    library: &LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
) -> Vec<ActivityScope> {
    let mut scopes = vec![ActivityScope::Installed, ActivityScope::All];
    scopes.extend(
        user.categories_in_order()
            .into_iter()
            .filter_map(|(cat, name)| {
                (!irori_ui::categories::games_in(&cat, library, user, index).is_empty())
                    .then(|| ActivityScope::Collection(cat, name.into()))
            }),
    );
    scopes
}

pub(crate) fn next_activity_scope(
    current: &ActivityScope,
    scopes: &[ActivityScope],
) -> ActivityScope {
    if scopes.is_empty() {
        return ActivityScope::Installed;
    }
    scopes[(slice_index(scopes, current) + 1) % scopes.len()].clone()
}

pub(crate) fn games_for_activity_scope(
    scope: &ActivityScope,
    library: &LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
) -> Vec<Arc<GameInfo>> {
    match scope {
        ActivityScope::Collection(cat, _) => {
            irori_ui::categories::games_in(cat, library, user, index)
        }
        ActivityScope::Installed | ActivityScope::All => {
            let installed_only = matches!(scope, ActivityScope::Installed);
            library
                .games
                .iter()
                .filter(|g| !g.is_dlc && (!installed_only || g.is_installed))
                .cloned()
                .collect()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MediaFilter {
    #[default]
    All,
    Screenshots,
    Clips,
}

impl MediaFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Screenshots, Self::Clips];

    pub fn next(self) -> Self {
        cycle_slice(&Self::ALL, self, 1)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::All => "bigpicture.activity.media.all",
            Self::Screenshots => "bigpicture.activity.media.screenshots",
            Self::Clips => "bigpicture.activity.media.clips",
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JournalBacklogFilter {
    #[default]
    Notes,
    Playing,
    Beaten,
    Backlog,
}

impl JournalBacklogFilter {
    pub const ALL: [Self; 4] = [Self::Notes, Self::Playing, Self::Beaten, Self::Backlog];

    pub fn next(self) -> Self {
        cycle_slice(&Self::ALL, self, 1)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Notes => "bigpicture.activity.journal.notes",
            Self::Playing => "bigpicture.activity.journal.playing",
            Self::Beaten => "bigpicture.activity.journal.beaten",
            Self::Backlog => "bigpicture.activity.journal.backlog",
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ActivityGameRow {
    pub game: Arc<GameInfo>,
    pub minutes: u64,
    pub sessions: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ActivitySummary {
    pub total_minutes: u64,
    pub sessions: usize,
    pub days_played: usize,
    pub streak_days: usize,
    pub top_games: Vec<ActivityGameRow>,
}

#[derive(Debug, Clone)]
pub(crate) struct CaptureRow {
    pub shot: Screenshot,
    pub game_id: Option<GameId>,
    pub game_title: SharedString,
    pub date_label: SharedString,
}

#[derive(Debug, Clone)]
pub(crate) struct UnlockRow {
    pub game_id: Option<GameId>,
    pub game_title: SharedString,
    pub unlock: Unlock,
    pub date_label: SharedString,
}

#[derive(Debug, Clone)]
pub struct NoteViewEntry {
    pub game_id: Option<GameId>,
    pub game_title: SharedString,
    pub day: NaiveDate,
    pub title: SharedString,
    pub text: SharedString,
    pub screenshot_count: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct BacklogGameRow {
    pub game: Arc<GameInfo>,
    pub status: PlayStatus,
    pub minutes: u64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct JournalBacklogCounts {
    pub notes: usize,
    pub playing: usize,
    pub beaten: usize,
    pub backlog: usize,
}

fn game_map(games: &[Arc<GameInfo>]) -> HashMap<String, Arc<GameInfo>> {
    games.iter().map(|g| (g.id().key(), g.clone())).collect()
}

fn resolve_game(
    by_key: &HashMap<String, Arc<GameInfo>>,
    key: &str,
) -> (Option<GameId>, SharedString) {
    match by_key.get(key) {
        Some(g) => (Some(g.id()), g.title.clone().into()),
        None => (None, key.to_owned().into()),
    }
}

pub(crate) fn format_unix_date(unix: i64) -> SharedString {
    Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
        .into()
}

pub(crate) fn format_rfc3339_date(ts: &str) -> SharedString {
    if ts.is_empty() {
        return SharedString::default();
    }
    DateTime::parse_from_rfc3339(ts)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ts.split('T').next().unwrap_or(ts).to_string())
        .into()
}

/// Compute playtime summary and ranked top-played games for `period`.
pub(crate) fn compute_activity_summary(
    sessions: &[Session],
    games: &[Arc<GameInfo>],
    user: &UserData,
    period: ActivityPeriod,
    today: NaiveDate,
) -> ActivitySummary {
    let by_key = game_map(games);
    let cutoff = period.cutoff_day(today);
    let (mut total_secs, mut session_count) = (0u64, 0usize);
    let (mut played_days, mut all_days) = (BTreeSet::new(), BTreeSet::new());
    let mut per_game: HashMap<String, (u64, usize)> = HashMap::new();

    for s in sessions
        .iter()
        .filter(|s| !s.crashed && by_key.contains_key(&s.game))
    {
        let day = if s.manual || s.precision != irori_services::SessionPrecision::Exact {
            let Some(date) = s
                .started
                .get(..10)
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            else {
                continue;
            };
            date
        } else {
            let Ok(dt) = DateTime::parse_from_rfc3339(&s.started) else {
                continue;
            };
            dt.with_timezone(&Local).date_naive()
        };
        if !s.manual && s.seconds >= 60 {
            all_days.insert(day);
        }
        if s.precision == irori_services::SessionPrecision::Month && period == ActivityPeriod::Week
        {
            continue;
        }
        if cutoff.is_some_and(|min_day| day < min_day) {
            continue;
        }
        total_secs = total_secs.saturating_add(s.seconds);
        let entry = per_game.entry(s.game.clone()).or_default();
        entry.0 = entry.0.saturating_add(s.seconds);
        if !s.manual {
            session_count += 1;
            if s.seconds >= 60 {
                played_days.insert(day);
            }
            entry.1 += 1;
        }
    }

    let mut streak = 0usize;
    let mut cursor = [today, today - Duration::days(1)]
        .into_iter()
        .find(|d| all_days.contains(d));
    while let Some(day) = cursor.filter(|d| all_days.contains(d)) {
        streak += 1;
        cursor = day.pred_opt();
    }

    let mut per_min: HashMap<String, (u64, usize)> = per_game
        .into_iter()
        .map(|(k, (secs, cnt))| {
            let mins = if period == ActivityPeriod::AllTime {
                secs / 60
            } else {
                (secs / 60).max(u64::from(secs > 0))
            };
            (k, (mins, cnt))
        })
        .collect();
    if period == ActivityPeriod::AllTime {
        for (key, rec) in &user.playtime {
            if rec.total_minutes > 0 && by_key.contains_key(key) {
                let entry = per_min.entry(key.clone()).or_default();
                entry.0 = entry.0.max(rec.total_minutes);
            }
        }
    }
    let mut sum_minutes = 0u64;
    let mut top_games: Vec<_> = per_min
        .into_iter()
        .filter(|(_, (mins, _))| *mins > 0)
        .filter_map(|(key, (minutes, sessions))| {
            sum_minutes = sum_minutes.saturating_add(minutes);
            by_key.get(&key).map(|game| ActivityGameRow {
                game: game.clone(),
                minutes,
                sessions,
            })
        })
        .collect();
    let total_minutes = if period == ActivityPeriod::AllTime {
        sum_minutes.max(total_secs / 60)
    } else {
        total_secs / 60
    };
    top_games.sort_by(|a, b| {
        b.minutes
            .cmp(&a.minutes)
            .then_with(|| b.sessions.cmp(&a.sessions))
            .then_with(|| title_cmp(&a.game.title, &b.game.title))
    });
    top_games.truncate(30);

    ActivitySummary {
        total_minutes,
        sessions: session_count,
        days_played: played_days.len(),
        streak_days: streak,
        top_games,
    }
}

/// Filter indexed screenshots and video clips by type and game search query.
pub(crate) fn filter_captures(
    index: &ScreenshotIndex,
    games: &[Arc<GameInfo>],
    filter: MediaFilter,
    query: &str,
) -> Vec<CaptureRow> {
    let by_key = game_map(games);
    let needle = query.trim().to_ascii_lowercase();
    index
        .shots
        .iter()
        .filter(|s| match filter {
            MediaFilter::All => true,
            MediaFilter::Screenshots => !s.video,
            MediaFilter::Clips => s.video,
        })
        .filter_map(|shot| {
            let (game_id, game_title) = resolve_game(&by_key, &shot.game);
            if !needle.is_empty()
                && !game_title.to_ascii_lowercase().contains(&needle)
                && !shot
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
            {
                return None;
            }
            Some(CaptureRow {
                shot: shot.clone(),
                game_id,
                game_title,
                date_label: format_unix_date(shot.taken),
            })
        })
        .collect()
}

/// Summarize library achievements and build recent unlock rows.
pub(crate) fn summarize_achievements(
    index: &AchievementIndex,
    games: &[Arc<GameInfo>],
) -> (AchievementTotals, Vec<UnlockRow>) {
    let by_key = game_map(games);
    let totals = index.totals(|key| by_key.contains_key(key), 40);
    let recent = totals
        .recent
        .iter()
        .map(|(key, unlock)| {
            let (game_id, game_title) = resolve_game(&by_key, key);
            UnlockRow {
                game_id,
                game_title,
                date_label: format_rfc3339_date(&unlock.at),
                unlock: unlock.clone(),
            }
        })
        .collect();
    (totals, recent)
}

/// Collect all journal notes (newest first) across the library.
pub(crate) fn collect_journal_notes(
    user: &UserData,
    games: &[Arc<GameInfo>],
) -> Vec<NoteViewEntry> {
    let by_key = game_map(games);
    let mut out = Vec::new();
    for (key, days) in &user.journal {
        let (game_id, game_title) = resolve_game(&by_key, key);
        for (&day, entries) in days {
            for entry in entries {
                let title: SharedString = if entry.title.trim().is_empty() {
                    entry
                        .text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim()
                        .to_string()
                        .into()
                } else {
                    entry.title.clone().into()
                };
                out.push(NoteViewEntry {
                    game_id: game_id.clone(),
                    game_title: game_title.clone(),
                    day,
                    title,
                    text: entry.text.clone().into(),
                    screenshot_count: entry.screenshots.len()
                        + usize::from(entry.capture.is_some()),
                });
            }
        }
    }
    out.sort_by(|a, b| {
        b.day
            .cmp(&a.day)
            .then_with(|| a.game_title.cmp(&b.game_title))
    });
    out
}

/// Collect backlog games matching a `JournalBacklogFilter` (`Playing`, `Beaten`, `Backlog`).
pub(crate) fn collect_backlog_games(
    user: &UserData,
    games: &[Arc<GameInfo>],
    filter: JournalBacklogFilter,
) -> Vec<BacklogGameRow> {
    let by_key = game_map(games);
    let mut out: Vec<_> = user
        .play_status
        .iter()
        .filter(|(_, rec)| match filter {
            JournalBacklogFilter::Playing => rec.status == PlayStatus::Playing,
            JournalBacklogFilter::Beaten => rec.status == PlayStatus::Beaten,
            JournalBacklogFilter::Backlog => {
                matches!(rec.status, PlayStatus::PlanToPlay | PlayStatus::OnHold)
            }
            JournalBacklogFilter::Notes => false,
        })
        .filter_map(|(key, rec)| {
            by_key.get(key).map(|game| BacklogGameRow {
                game: game.clone(),
                status: rec.status,
                minutes: user.playtime.get(key).map_or(0, |p| p.total_minutes),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.minutes
            .cmp(&a.minutes)
            .then_with(|| title_cmp(&a.game.title, &b.game.title))
    });
    out
}

pub(crate) fn journal_backlog_counts(
    user: &UserData,
    games: &[Arc<GameInfo>],
) -> JournalBacklogCounts {
    let by_key = game_map(games);
    let mut counts = JournalBacklogCounts {
        notes: user
            .journal
            .values()
            .flat_map(|days| days.values())
            .map(Vec::len)
            .sum(),
        ..Default::default()
    };
    for (key, rec) in &user.play_status {
        if !by_key.contains_key(key) {
            continue;
        }
        match rec.status {
            PlayStatus::Playing => counts.playing += 1,
            PlayStatus::Beaten => counts.beaten += 1,
            PlayStatus::PlanToPlay | PlayStatus::OnHold => counts.backlog += 1,
            PlayStatus::NotPlayed | PlayStatus::Abandoned => {}
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;
    use std::path::PathBuf;

    fn test_game(app: &str, title: &str) -> Arc<GameInfo> {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                ..Default::default()
            }
            .finalize(),
        )
    }

    #[test]
    fn activity_summary_filters_by_period_and_counts_streak() {
        let g1 = test_game("100", "Alpha");
        let g2 = test_game("200", "Bravo");
        let today = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let sessions = vec![
            Session {
                game: g1.id().key(),
                started: "2026-06-15T12:00:00+00:00".into(),
                seconds: 3600,
                ..Default::default()
            },
            Session {
                game: g1.id().key(),
                started: "2026-06-14T12:00:00+00:00".into(),
                seconds: 1800,
                ..Default::default()
            },
            Session {
                game: g2.id().key(),
                started: "2026-01-10T12:00:00+00:00".into(),
                seconds: 7200,
                ..Default::default()
            },
        ];
        let week = compute_activity_summary(
            &sessions,
            &[g1.clone(), g2.clone()],
            &UserData::default(),
            ActivityPeriod::Week,
            today,
        );
        assert_eq!(week.total_minutes, 90);
        assert_eq!(week.sessions, 2);
        assert_eq!(week.days_played, 2);
        assert_eq!(week.streak_days, 2);
        assert_eq!(week.top_games.len(), 1);
        assert_eq!(week.top_games[0].game.title, "Alpha");

        let all = compute_activity_summary(
            &sessions,
            &[g1, g2],
            &UserData::default(),
            ActivityPeriod::AllTime,
            today,
        );
        assert_eq!(all.total_minutes, 210);
        assert_eq!(all.top_games.len(), 2);
        assert_eq!(all.top_games[0].game.title, "Bravo");
    }

    #[test]
    fn filter_captures_respects_media_kind_and_game_query() {
        let g1 = test_game("100", "Hollow Knight");
        let g2 = test_game("200", "Cyberpunk");
        let index = ScreenshotIndex {
            shots: vec![
                Screenshot {
                    path: PathBuf::from("/shots/hk.png"),
                    taken: 1_700_000_000,
                    game: g1.id().key(),
                    video: false,
                },
                Screenshot {
                    path: PathBuf::from("/clips/cp.mp4"),
                    taken: 1_700_000_100,
                    game: g2.id().key(),
                    video: true,
                },
            ],
            folders: Vec::new(),
        };
        let games = vec![g1, g2];
        assert_eq!(
            filter_captures(&index, &games, MediaFilter::All, "").len(),
            2
        );
        assert_eq!(
            filter_captures(&index, &games, MediaFilter::Screenshots, "").len(),
            1
        );
        assert_eq!(
            filter_captures(&index, &games, MediaFilter::Clips, "").len(),
            1
        );
        let filtered = filter_captures(&index, &games, MediaFilter::All, "cyber");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].game_title.as_ref(), "Cyberpunk");
    }

    #[test]
    fn activity_summary_excludes_games_outside_scope() {
        let g1 = test_game("1", "InstalledGame");
        let g2 = test_game("2", "UninstalledGame");
        let today = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let sessions = vec![
            Session {
                game: g1.id().key(),
                started: "2026-12-12T10:00:00+00:00".into(),
                seconds: 1800,
                ..Default::default()
            },
            Session {
                game: g2.id().key(),
                started: "2026-12-12T11:00:00+00:00".into(),
                seconds: 7200,
                ..Default::default()
            },
        ];
        let mut user = UserData::default();
        user.playtime.insert(
            g2.id().key(),
            irori_core::game::PlaytimeRecord {
                total_minutes: 6000,
                ..Default::default()
            },
        );
        let scoped = compute_activity_summary(
            &sessions,
            std::slice::from_ref(&g1),
            &user,
            ActivityPeriod::AllTime,
            today,
        );
        assert_eq!(scoped.total_minutes, 30);
        assert_eq!(scoped.sessions, 1);
        assert_eq!(scoped.top_games.len(), 1);
        assert_eq!(scoped.top_games[0].game.title, "InstalledGame");
    }
}
