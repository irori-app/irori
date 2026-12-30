//! The optional row above the grid: "Continue playing" or favourites, chosen
//! by the `libraryTopSection` setting.

use std::sync::Arc;

use gpui_kit::SharedString;
use irori_core::{GameId, GameInfo, Runner};
use irori_services::{LibrarySnapshot, UserData};
use irori_settings_schema::LibraryTopSection;
use irori_ui::i18n::t;

/// What the top row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopKind {
    /// Recently played installed games as large landscape cards with a Play button.
    ContinuePlaying,
    Favourites,
}

impl TopKind {
    pub fn title(self) -> SharedString {
        t(match self {
            TopKind::ContinuePlaying => "library.top.continue_playing",
            TopKind::Favourites => "library.top.favourites",
        })
    }
}

/// Parse a `GameId::key()` string.
pub fn parse_key(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// Games of the top row. Hidden games are left out unless `show_hidden`;
/// recently played games include only installed titles and keep
/// most-recent-first order. Favourites put the most recently played first, so
/// the row's large first card is the favourite the user is playing now;
/// favourites never played follow by title.
pub fn top_games(
    setting: LibraryTopSection,
    max_recent: usize,
    show_hidden: bool,
    user: &UserData,
    lookup: &dyn Fn(&GameId) -> Option<Arc<GameInfo>>,
) -> Option<(TopKind, Vec<Arc<GameInfo>>)> {
    let visible = |g: &Arc<GameInfo>| show_hidden || !user.hidden.contains(&g.id().key());
    let (kind, games) = match setting {
        LibraryTopSection::Disabled => return None,
        LibraryTopSection::RecentlyPlayed | LibraryTopSection::RecentlyPlayedInstalled => {
            let keys = user.recent_keys();
            let games: Vec<_> = keys
                .iter()
                .filter_map(|k| parse_key(k))
                .filter_map(|id| lookup(&id))
                .filter(|g| g.is_installed)
                .filter(visible)
                .take(max_recent.max(1))
                .collect();
            (TopKind::ContinuePlaying, games)
        }
        LibraryTopSection::Favourites => {
            let mut games: Vec<_> = user
                .favourites
                .iter()
                .filter_map(|k| parse_key(k))
                .filter_map(|id| lookup(&id))
                .filter(visible)
                .collect();
            let order = recency_ranks(user);
            irori_core::util::sort_by(&mut games, |a, b| {
                let rank = |g: &Arc<GameInfo>| order.get(&g.id().key()).copied();
                match (rank(a), rank(b)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => a.sort_title.cmp(&b.sort_title),
                }
            });
            (TopKind::Favourites, games)
        }
    };
    (!games.is_empty()).then_some((kind, games))
}

/// Games with recorded playtime, the most recently played first.
fn played_by_recency(user: &UserData) -> Vec<String> {
    let mut played: Vec<(&String, &str)> = user
        .playtime
        .iter()
        .filter_map(|(k, r)| Some((k, r.last_played.as_deref()?)))
        .collect();
    // RFC 3339 timestamps in one offset sort chronologically as text.
    irori_core::util::sort_by(&mut played, |a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    played.into_iter().map(|(k, _)| k.clone()).collect()
}

/// Each played game's place, most recent first: Irori's own history, then
/// what recorded playtime says of games the history doesn't hold (such as
/// those last played before importing from Heroic).
fn recency_ranks(user: &UserData) -> std::collections::HashMap<String, usize> {
    let mut ranks = std::collections::HashMap::new();
    for key in user.recent.iter().cloned().chain(played_by_recency(user)) {
        let next = ranks.len();
        ranks.entry(key).or_insert(next);
    }
    ranks
}

#[derive(Debug, Clone)]
struct Key {
    revision: u64,
    user: Arc<UserData>,
    setting: LibraryTopSection,
    max: usize,
    show_hidden: bool,
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && Arc::ptr_eq(&self.user, &other.user)
            && self.setting == other.setting
            && self.max == other.max
            && self.show_hidden == other.show_hidden
    }
}

impl Eq for Key {}

/// [`top_games`] cached by library revision, user-data identity and settings.
#[derive(Default)]
pub struct TopCache {
    key: Option<Key>,
    value: Option<(TopKind, Arc<[Arc<GameInfo>]>)>,
}

impl TopCache {
    pub fn get(
        &mut self,
        setting: LibraryTopSection,
        max_recent: usize,
        show_hidden: bool,
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
    ) -> Option<(TopKind, Arc<[Arc<GameInfo>]>)> {
        let key = Key {
            revision: library.revision,
            user: user.clone(),
            setting,
            max: max_recent,
            show_hidden,
        };
        if self.key.as_ref() != Some(&key) {
            self.value = top_games(setting, max_recent, show_hidden, user, &|id| {
                library.get(id).cloned()
            })
            .map(|(k, g)| (k, g.into()));
            self.key = Some(key);
        }
        self.value.clone()
    }
}

#[cfg(test)]
mod tests;
