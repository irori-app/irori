//! One pass with a bounded set of winners, even when the entire library matches.
use super::*;
use crate::host::models::{AchievementIndex, CategoryIndex, LibrarySnapshot, UserData};
pub(super) struct Projection<'a> {
    pub user: &'a UserData,
    pub games: &'a LibrarySnapshot,
    pub cats: &'a CategoryIndex,
    pub trophies: Option<&'a AchievementIndex>,
    pub kit: Option<&'a Kit>,
    pub now: i64,
    pub seed: u64,
}
impl Projection<'_> {
    pub fn run(self, p: &Part, provider: Option<&addons::ExtCollection>, r: &mut Reading) {
        let Self {
            user,
            games,
            cats,
            trophies,
            kit,
            now,
            seed,
        } = self;
        let bind = p.binding.as_deref();
        let query = bind.and_then(|b| b.query.as_ref());
        if provider.is_none() && p.source == Source::Extension || bind.is_some_and(|b| b.series) {
            return;
        }
        let category = user.categories.get(&p.value);
        let smart = user
            .smart_categories
            .iter()
            .find(|(_, c)| c.name == p.value)
            .map(|(id, _)| id);
        let mut winners = Vec::new();
        let limit = query
            .and_then(|q| q.limit)
            .map_or_else(|| capacity(p.source), usize::from);
        for game in &games.games {
            let id = game.id();
            let k = id.key_str();
            let key = k.as_str();
            if user.hidden.contains(key) {
                continue;
            }
            let record = user.playtime.get(key);
            let last = record.and_then(|v| v.last_played.as_deref());
            let minutes = record.map_or(0, |v| v.total_minutes);
            let played = minutes > 0 || last.is_some();
            let allowed = match p.source {
                Source::Pin | Source::Picture => {
                    if p.value.is_empty() {
                        user.pinned_games.iter().any(|k| k == key)
                    } else {
                        game.title.eq_ignore_ascii_case(&p.value) || p.value == key
                    }
                }
                Source::Extension => provider.is_some_and(|e| e.game_keys.contains(key)),
                Source::Rediscover => discover(
                    &p.value,
                    last,
                    minutes,
                    trophies
                        .and_then(|idx| idx.games.get(key))
                        .map(|s| (s.unlocked, s.total)),
                    now,
                ),
                Source::Retro => id.runner == crate::host::Runner::Emulation,
                Source::Resume => last.is_some() && !user.recent_dismissed.contains(key),
                _ => true,
            };
            if !allowed
                || !accepts(
                    p.filter,
                    game.is_installed,
                    played,
                    user.favourites.contains(key),
                    category.is_some_and(|set| set.contains(key))
                        || smart.is_some_and(|id| cats.contains(id, &game.id())),
                    id.runner.id().eq_ignore_ascii_case(&p.value)
                        || id.runner.store_name().eq_ignore_ascii_case(&p.value),
                )
            {
                continue;
            }
            let pct = if bind.is_some_and(Progress::trophies) {
                trophies
                    .as_ref()
                    .and_then(|idx| idx.games.get(key))
                    .and_then(|a| percentage(a.unlocked, a.total))
            } else {
                None
            };
            if let Some(q) = query {
                let facts = Facts {
                    installed: game.is_installed,
                    played,
                    favourite: user.favourites.contains(key),
                    genres: &game.genres,
                    store: id.runner.id(),
                    minutes,
                    achievements: pct,
                    idle_days: days_since(last, now),
                };
                if !q.accepts(&facts, kit) {
                    continue;
                }
            }
            r.count += 1;
            r.minutes = r.minutes.saturating_add(minutes);
            if p.source == Source::Latest {
                if let Some(s) = trophies.as_ref().and_then(|idx| idx.games.get(key)) {
                    for u in &s.recent {
                        r.badge(
                            game,
                            (&u.at, &u.name, &u.icon),
                            u.rarity,
                            (s.unlocked, s.total),
                        );
                    }
                }
                continue;
            }
            if matches!(p.source, Source::Achievements | Source::Retro) {
                if let Some(a) = trophies.as_ref().and_then(|idx| idx.games.get(key)) {
                    r.unlocked = r.unlocked.saturating_add(a.unlocked);
                    r.total = r.total.saturating_add(a.total);
                    r.points = r.points.saturating_add(a.points_unlocked);
                    if let Some(u) = a.recent.first()
                        && r.recent.as_ref().is_none_or(|(at, _)| at < &u.at)
                    {
                        r.recent = Some((u.at.clone(), u.name.clone()));
                    }
                }
                continue;
            }
            if matches!(p.source, Source::Count | Source::Playtime) {
                continue;
            }
            let score = match query.map(|q| q.order) {
                None => distance(p, last, minutes, seed, key),
                Some(Order::Title) => (0, game.title.to_lowercase()),
                Some(Order::Recent) => (0, last.unwrap_or_default().to_owned()),
                Some(Order::Minutes) => (minutes, String::new()),
                Some(Order::Achievements) => (pct.map_or(0, |v| u64::from(v) + 1), String::new()),
                Some(Order::Library) => (0, String::new()),
            };
            let at = if query.is_some_and(|q| q.order == Order::Title) {
                winners.partition_point(|v| v <= &score)
            } else {
                winners.partition_point(|v| v >= &score)
            };
            if at < limit {
                winners.insert(at, score);
                winners.truncate(limit);
                if bind.is_some() {
                    r.percent.insert(at, pct);
                    r.percent.truncate(limit);
                }
                r.games.insert(at, game.clone());
                r.games.truncate(limit);
            }
            if query.is_none()
                && r.games.len() == limit
                && !matches!(
                    p.source,
                    Source::Random | Source::Resume | Source::Rediscover
                )
                && !matches!(p.filter, Filter::Recent | Filter::MostPlayed)
            {
                break;
            }
        }
    }
}
