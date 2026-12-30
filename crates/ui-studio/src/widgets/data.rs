//! One bounded projection per visible dashboard. Scan immutable snapshots on
//! the backend executor, never sort the user's library or retain full lists.
use super::*;
use gpui_kit::{Entity, Task};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(super) struct Reading {
    pub games: Vec<Arc<GameInfo>>,
    pub count: usize,
    pub minutes: u64,
    pub unlocked: usize,
    pub total: usize,
    pub points: u64,
    pub recent: Option<(String, String)>,
    pub activity: [usize; 28],
    pub headline: Option<(String, String)>,
}
#[derive(Default)]
pub(super) struct Live {
    pub panel: Option<Arc<Panel>>,
    pub values: Vec<Reading>,
    load: Option<Task<()>>,
    clock: Option<Task<()>>,
    pub seed: u64,
}

fn accepts(
    f: Filter,
    installed: bool,
    played: bool,
    fav: bool,
    category: bool,
    store: bool,
) -> bool {
    match f {
        Filter::All | Filter::MostPlayed => true,
        Filter::Installed => installed,
        Filter::Favourites => fav,
        Filter::Unplayed => !played,
        Filter::Category => category,
        Filter::Store => store,
        Filter::Recent => played,
    }
}
fn rank(seed: u64, k: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (seed, k).hash(&mut h);
    h.finish()
}
fn distance(p: &Part, last: Option<&str>, minutes: u64, seed: u64, k: &str) -> (u64, String) {
    if p.source == Source::Random {
        (rank(seed, k), String::new())
    } else if p.source == Source::Resume || p.filter == Filter::Recent {
        (0, last.unwrap_or_default().to_owned())
    } else if p.filter == Filter::MostPlayed {
        (minutes, String::new())
    } else {
        (0, String::new())
    }
}
fn has(panel: &Panel, source: Source) -> bool {
    panel
        .tiles
        .iter()
        .flat_map(|t| &t.parts)
        .any(|p| p.source == source)
}
impl Live {
    pub fn attach(panel: Arc<Panel>, cx: &mut Context<Self>) -> Self {
        let m = irori_ui::models(cx).clone();
        cx.observe(&m.library, |s, _, cx| s.refresh(cx)).detach();
        if has(&panel, Source::Downloads) {
            cx.observe(&m.downloads, |_, _, cx| cx.notify()).detach();
        }
        if has(&panel, Source::Activity) {
            cx.observe(&m.sessions, |s, _, cx| s.refresh(cx)).detach();
        }
        if has(&panel, Source::News) {
            cx.observe(&m.news, |s, _, cx| s.refresh(cx)).detach();
        }
        if has(&panel, Source::Extension)
            && let Some(e) = addons::ensure_ext_collections(cx)
        {
            cx.observe(&e, |s, _, cx| s.refresh(cx)).detach();
        }
        let mut live = Self {
            seed: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
            panel: Some(panel),
            ..Self::default()
        };
        live.refresh(cx);
        live
    }
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        if self.clock.is_some() {
            return;
        }
        self.clock = Some(cx.spawn(async move |this, cx| {
            let elapsed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            cx.background_executor()
                .timer(std::time::Duration::from_secs(60 - elapsed % 60))
                .await;
            if let Err(err) = this.update(cx, |s, cx| {
                s.clock = None;
                cx.notify()
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        }));
    }
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.clone() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let lib = irori_ui::models(cx).library.read(cx);
        let (games, user, cats) = (
            lib.snapshot.clone(),
            lib.user.clone(),
            lib.categories.clone(),
        );
        let ext = if has(&panel, Source::Extension) {
            addons::ext_collections_with_rev(cx).1
        } else {
            Default::default()
        };
        let headlines = has(&panel, Source::News)
            .then(|| addons::hook(cx, |h| h.headlines).map(|read| read(cx)))
            .flatten();
        let seed = self.seed;
        let task = irori_ui::state::run_infallible(cx, async move {
            let news = if let Some(n) = headlines {
                n.await.unwrap_or_default()
            } else {
                vec![]
            };
            let trophies = if has(&panel, Source::Achievements) || has(&panel, Source::Retro) {
                Some(b.achievement_index().await)
            } else {
                None
            };
            let worker = b.clone();
            b.spawn_blocking(move || {
                let mut values = Vec::new();
                let mut activity = [0usize; 28];
                if has(&panel, Source::Activity) {
                    for s in worker.visible_sessions() {
                        if !s.crashed
                            && !user.hidden.contains(&s.game)
                            && let Some(day) = activity_day(&s.started)
                        {
                            activity[27 - day] += 1;
                        }
                    }
                }
                for (index, p) in panel.tiles.iter().flat_map(|t| &t.parts).enumerate() {
                    let mut r = Reading::default();
                    if p.source == Source::Activity {
                        r.activity = activity;
                    }
                    if p.source == Source::News {
                        r.headline = news
                            .iter()
                            .find(|(s, _)| p.value.is_empty() || s.eq_ignore_ascii_case(&p.value))
                            .cloned();
                    }
                    if !p.source.games()
                        || (p.source == Source::Picture
                            && matches!(p.value.as_str(), "" | "Tide" | "Summit" | "Dawn"))
                    {
                        values.push(r);
                        continue;
                    }
                    let provider = ext.iter().find(|e| e.key == p.value);
                    let category = user.categories.get(&p.value);
                    let smart = user
                        .smart_categories
                        .iter()
                        .find(|(_, c)| c.name == p.value)
                        .map(|(id, _)| id);
                    let mut winners = Vec::new();
                    let limit = if matches!(p.source, Source::Shelf | Source::Extension) {
                        6
                    } else {
                        1
                    };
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
                            Source::Extension => {
                                provider.is_some_and(|e| e.game_keys.contains(key))
                            }
                            Source::Retro => id.runner == irori_core::Runner::Emulation,
                            Source::Resume => {
                                last.is_some() && !user.recent_dismissed.contains(key)
                            }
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
                        r.count += 1;
                        r.minutes = r.minutes.saturating_add(minutes);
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
                        let score =
                            distance(p, last, minutes, seed.wrapping_add(index as u64), key);
                        let at = winners.partition_point(|v| v >= &score);
                        if at < limit {
                            winners.insert(at, score);
                            winners.truncate(limit);
                            r.games.insert(at, game.clone());
                            r.games.truncate(limit);
                        }
                        if r.games.len() == limit
                            && !matches!(p.source, Source::Random | Source::Resume)
                            && !matches!(p.filter, Filter::Recent | Filter::MostPlayed)
                        {
                            break;
                        }
                    }
                    values.push(r);
                }
                values
            })
            .await
            .unwrap_or_default()
        });
        self.load = Some(cx.spawn(async move |this, cx| {
            let Some(result) = task.abort_on_drop().await else {
                return;
            };
            if let Err(err) = this.update(cx, |s, cx| {
                s.values = result;
                cx.notify()
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        }));
        cx.notify();
    }
}
pub(super) fn reroll(state: &Entity<Live>, cx: &mut App) {
    state.update(cx, |live, cx| {
        live.seed = live.seed.wrapping_add(1);
        live.refresh(cx)
    });
}

#[cfg(test)]
mod tests;
