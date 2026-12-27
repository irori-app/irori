//! Year in review data, motion, stories, shareable cards, and full-window view.

pub mod analytics;
pub mod card;
mod chrome;
pub mod compute;
mod export;
pub mod motion;
pub mod primitives;
mod stories_analytics;
mod stories_core;
mod stories_library;
pub mod view;

pub use compute::{YearReview, offered_year};
pub use view::{YEAR_REVIEW_CONTEXT, YearReviewView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Story {
    Intro,
    Numbers,
    Comparisons,
    GuessTop3,
    TopGame,
    TopGames,
    Genres,
    Months,
    Rhythm,
    Heatmap,
    Records,
    LongestSessions,
    LongestBreak,
    Comebacks,
    NewAndBeaten,
    Goal,
    Achievements,
    Captures,
    Stores,
    Badges,
    Summary,
}

impl Story {
    /// Suggested auto-advance reading duration in milliseconds.
    pub fn auto_advance_ms(self) -> u64 {
        match self {
            Self::Intro | Self::TopGame | Self::LongestBreak => 6_500,
            Self::Heatmap | Self::Badges | Self::Genres | Self::Achievements | Self::Captures => {
                8_500
            }
            _ => 7_500,
        }
    }

    /// True for interactive stories that should pause auto-advance until user action.
    pub fn pauses_auto_advance(self) -> bool {
        matches!(self, Self::GuessTop3 | Self::Summary)
    }
}

pub fn stories(r: &YearReview) -> Vec<Story> {
    if r.is_empty() {
        return Vec::new();
    }
    let heatmap_cells = r.heatmap.iter().flatten().filter(|&&s| s > 0).count();
    [
        (Story::Intro, true),
        (Story::Numbers, true),
        (Story::Comparisons, !r.extras.comparisons.is_empty()),
        (Story::GuessTop3, r.extras.guess_candidates.len() >= 4),
        (Story::TopGame, !r.games.is_empty()),
        (Story::TopGames, r.games.len() > 1),
        (Story::Genres, !r.extras.genres.is_empty()),
        (
            Story::Months,
            r.months.iter().filter(|m| **m > 0).count() > 1,
        ),
        (Story::Rhythm, r.daypart().is_some()),
        (Story::Heatmap, r.sessions >= 2 && heatmap_cells >= 2),
        (
            Story::Records,
            r.longest_session.is_some()
                || r.longest_streak.is_some_and(|run| run.days > 1)
                || r.busiest_day.is_some(),
        ),
        (Story::LongestSessions, r.longest_sessions.len() >= 2),
        (Story::LongestBreak, r.longest_break.is_some()),
        (Story::Comebacks, !r.comebacks.is_empty()),
        (
            Story::NewAndBeaten,
            !r.new_games.is_empty() || !r.beaten.is_empty(),
        ),
        (Story::Goal, r.extras.goal.is_some()),
        (Story::Achievements, r.extras.achievements.is_some()),
        (Story::Captures, r.extras.captures.is_some()),
        (Story::Stores, r.stores.len() > 1 || !r.systems.is_empty()),
        (Story::Badges, !r.extras.badges.is_empty()),
        (Story::Summary, true),
    ]
    .into_iter()
    .filter_map(|(s, shown)| shown.then_some(s))
    .collect()
}
