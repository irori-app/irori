//! External inputs and cache invalidation key for smart-category evaluation.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::NaiveDate;
use irori_core::GameId;

use crate::sessions::SessionStats;
use crate::{LibrarySnapshot, UserData};
use irori_file_achievements::index::AchievementIndex;

/// HowLongToBeat times per game key, as far as they are known
/// (learned when a game's page looked them up). `revision` changes with
/// every change, so cached answers know when to look again.
#[derive(Debug, Clone, Default)]
pub struct HltbTimes {
    pub revision: u64,
    pub hours: Arc<HashMap<String, u32>>,
    /// All three completion milestones `[main, main_extra, completionist]` in
    /// minutes (falls back to `[hours * 60, 0, 0]` for legacy caches).
    pub minutes: Arc<HashMap<String, [u32; 3]>>,
}

/// What answers read besides the library and the user data.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub hltb: HltbTimes,
    /// How often and how long games were played ([`crate::sessions::stats`]).
    pub plays: Arc<SessionStats>,
    /// Games with an update waiting; a new `Arc` per change.
    pub updates: Arc<HashSet<GameId>>,
    /// Per-game achievement progress index; a new `Arc` per change.
    pub achievements: Arc<AchievementIndex>,
    /// Per-game Wine/Proton prefix identifiers (managed id and/or canonical path).
    pub game_prefixes: Arc<HashMap<GameId, Vec<String>>>,
}

/// What an index was worked out from; an index is current while these are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexKey {
    /// The library snapshot's revision.
    pub revision: u64,
    /// The user data's identity (a new `Arc` is published per change).
    pub user: usize,
    /// [`HltbTimes::revision`].
    pub hltb: u64,
    /// Local today, for "last played" rules.
    pub today: Option<NaiveDate>,
    /// [`SessionStats::revision`].
    pub plays: u64,
    /// The waiting updates' identity.
    pub updates: usize,
    /// The achievement index's identity.
    pub achievements: usize,
    /// The prefix map's identity.
    pub prefixes: usize,
}

impl IndexKey {
    pub fn new(library: &LibrarySnapshot, user: &Arc<UserData>, inputs: &Inputs) -> Self {
        Self {
            revision: library.revision,
            user: Arc::as_ptr(user) as usize,
            hltb: inputs.hltb.revision,
            today: Some(chrono::Local::now().date_naive()),
            plays: inputs.plays.revision,
            updates: Arc::as_ptr(&inputs.updates) as *const () as usize,
            achievements: Arc::as_ptr(&inputs.achievements) as *const () as usize,
            prefixes: Arc::as_ptr(&inputs.game_prefixes) as *const () as usize,
        }
    }
}

fn parse_ymd_fast(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    (b.len() >= 10 && b.get(4) == Some(&b'-') && b.get(7) == Some(&b'-')).then_some(())?;
    NaiveDate::from_ymd_opt(
        s.get(..4)?.parse().ok()?,
        s.get(5..7)?.parse().ok()?,
        s.get(8..10)?.parse().ok()?,
    )
}

/// How many local calendar days before `today` the time `stamp` was:
/// RFC 3339 times count by their day in `tz` (a game played at 23:30 local
/// time was played that day, whatever the UTC date), plain `YYYY-MM-DD`
/// dates as written.
pub(crate) fn days_ago<Tz: chrono::TimeZone>(
    stamp: &str,
    today: NaiveDate,
    tz: &Tz,
) -> Option<i64> {
    let day = if stamp.len() == 10 {
        parse_ymd_fast(stamp)?
    } else {
        chrono::DateTime::parse_from_rfc3339(stamp)
            .map(|at| at.with_timezone(tz).date_naive())
            .ok()
            .or_else(|| parse_ymd_fast(stamp))?
    };
    Some((today - day).num_days())
}
