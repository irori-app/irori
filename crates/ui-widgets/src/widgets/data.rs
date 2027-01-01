//! One bounded projection per visible dashboard. Scan immutable snapshots on
//! the backend executor, never sort the user's library or retain full lists.
use super::*;
use irori_packs::desktop::{Evaluate, Facts, Progress};
mod scan;
use gpui_kit::{Entity, Task};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Default)]
pub(super) struct Reading {
    // Share the service snapshot only for selection-dependent progress.
    pub index: Option<Arc<crate::host::models::AchievementIndex>>,
    pub percent: Vec<Option<u16>>,
    pub missing: bool,
    pub series: Vec<u16>,
    pub metric: Option<u32>,
    pub caption: Option<String>,
    pub graphic: Option<Arc<gpui_kit::Image>>,
    pub graphic_hash: Option<u64>,

    pub latest: Vec<Badge>,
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
#[derive(Clone)]
pub(super) struct Badge {
    pub game: Arc<GameInfo>,
    pub time: i64,
    pub name: String,
    pub icon: String,
    pub detail: String,
    pub fraction: f32,
}
pub(super) fn discover(
    mode: &str,
    last: Option<&str>,
    minutes: u64,
    progress: Option<(usize, usize)>,
    now: i64,
) -> bool {
    if mode == "near" {
        return progress.is_some_and(|(u, t)| u < t && u.saturating_mul(5) >= t.saturating_mul(4));
    }
    if mode == "new" {
        return last.is_none() && minutes == 0;
    }
    if mode == "paused" && (minutes < 60 || progress.is_some_and(|(u, t)| t > 0 && u >= t)) {
        return false;
    }
    let days = match mode {
        "30" => 30,
        "180" => 180,
        _ => 90,
    };
    last.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|v| now - v.timestamp() >= days * 86400)
}
const MAX_INLINE_PNG_CACHE: usize = 32;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn drop_cached_image(img: Arc<gpui_kit::Image>, cx: &mut App) {
    cx.defer(move |cx| {
        for win in cx.windows() {
            crate::host::art::drop_image_asset_in(img.clone(), win, cx);
        }
        img.remove_asset(cx);
    });
}

#[derive(Default)]
pub(super) struct Live {
    pub social: live_tools::Social,
    pub panel: Option<Arc<Panel>>,
    pub values: Arc<Vec<Reading>>,
    load: Option<Task<()>>,
    clock: Option<Task<()>>,
    clock_auto: bool,
    png_cache: std::collections::HashMap<u64, Arc<gpui_kit::Image>>,
    pub seed: u64,
    pub slide: usize,
    pub selected: Option<Arc<GameInfo>>,
    pub manual: Vec<usize>,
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
    if matches!(p.source, Source::Random | Source::Rediscover) {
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
impl Reading {
    fn badge(
        &mut self,
        game: &Arc<GameInfo>,
        (at, name, icon): (&str, &str, &str),
        rarity: f32,
        (unlocked, total): (usize, usize),
    ) {
        let Ok(when) = chrono::DateTime::parse_from_rfc3339(at) else {
            return;
        };
        let time = when.timestamp();
        let at = self.latest.partition_point(|item| item.time >= time);
        if at >= 5 {
            return;
        }
        let rarity = if rarity > 0. {
            format!(" · {rarity:.1}%")
        } else {
            String::new()
        };
        self.latest.insert(
            at,
            Badge {
                game: game.clone(),
                time,
                name: name.to_owned(),
                icon: icon.to_owned(),
                detail: format!(
                    "{}{} · {} / {}",
                    when.format("%d/%m/%Y"),
                    rarity,
                    unlocked,
                    total
                ),
                fraction: unlocked as f32 / total.max(1) as f32,
            },
        );
        self.latest.truncate(5);
    }
}
fn capacity(source: Source) -> usize {
    if matches!(
        source,
        Source::Shelf | Source::Extension | Source::Slideshow
    ) {
        6
    } else {
        1
    }
}
fn needs_index(panel: &Panel) -> bool {
    has(panel, Source::Achievements)
        || has(panel, Source::Retro)
        || has(panel, Source::Latest)
        || panel.tiles.iter().flat_map(|t| &t.parts).any(|p| {
            p.binding.as_deref().is_some_and(Progress::trophies)
                || (p.source == Source::Rediscover && matches!(p.value.as_str(), "near" | "paused"))
        })
}
pub(super) fn percentage(u: usize, t: usize) -> Option<u16> {
    (t > 0).then(|| (u.min(t).saturating_mul(100) / t) as u16)
}
fn days_since(last: Option<&str>, now: i64) -> Option<u64> {
    let stamp = chrono::DateTime::parse_from_rfc3339(last?)
        .ok()?
        .timestamp();
    Some(now.saturating_sub(stamp).max(0) as u64 / 86400)
}
fn same_query(a: &Part, b: &Part) -> bool {
    a.source == b.source
        && a.filter == b.filter
        && a.value == b.value
        && a.binding
            .as_deref()
            .zip(b.binding.as_deref())
            .is_some_and(|(x, y)| {
                x.query == y.query && x.trophies() == y.trophies() && x.series == y.series
            })
}
impl Live {
    pub fn advance(&mut self, i: usize) {
        if self.manual.len() <= i {
            self.manual.resize(i + 1, 0);
        }
        if let Some(slot) = self.manual.get_mut(i) {
            *slot = slot.wrapping_add(1);
        }
    }
    pub fn position(&self, i: usize, moving: bool) -> usize {
        self.manual
            .get(i)
            .copied()
            .unwrap_or(0)
            .wrapping_add(if moving { self.slide } else { 0 })
    }

    pub fn attach(panel: Arc<Panel>, cx: &mut Context<Self>) -> Self {
        let m = crate::host::models(cx).clone();
        cx.observe(&m.library, |s, _, cx| s.refresh(cx)).detach();
        if has(&panel, Source::Music) {
            cx.observe(&m.now_playing, |_, _, cx| cx.notify()).detach();
            if let Some(a) = irori_ui::ambient_media::try_controller(cx) {
                cx.observe(&a, |_, _, cx| cx.notify()).detach();
            }
        }
        if has(&panel, Source::Friends) {
            cx.observe(&m.accounts, |s, _, cx| {
                s.social = Default::default();
                cx.notify()
            })
            .detach();
        }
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
        cx.on_release(|s: &mut Self, cx| {
            for (_, img) in s.png_cache.drain() {
                drop_cached_image(img, cx);
            }
        })
        .detach();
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
    pub fn tick(&mut self, auto: bool, cx: &mut Context<Self>) {
        // Reschedule immediately when switching from 60s clock to 8s slideshow.
        if self.clock.is_some() && (!auto || self.clock_auto) {
            return;
        }
        self.clock_auto = auto;
        self.clock = Some(cx.spawn(async move |this, cx| {
            let elapsed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            cx.background_executor()
                .timer(std::time::Duration::from_secs(if auto {
                    8
                } else {
                    60 - elapsed % 60
                }))
                .await;
            if let Err(err) = this.update(cx, |s, cx| {
                s.clock = None;
                s.clock_auto = false;
                if auto {
                    s.slide = s.slide.wrapping_add(1);
                }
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
        let b = crate::host::backend(cx);
        let lib = crate::host::models(cx).library.read(cx);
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
        let cached_pngs: std::collections::HashSet<u64> = self.png_cache.keys().copied().collect();
        let task = crate::host::state::run_infallible(cx, async move {
            let news = if let Some(n) = headlines {
                n.await.unwrap_or_default()
            } else {
                vec![]
            };
            let trophies = if needs_index(&panel) {
                Some(b.achievement_index().await)
            } else {
                None
            };
            let worker = b.clone();
            b.spawn_blocking(move || {
                let now = chrono::Utc::now().timestamp();
                let mut values: Vec<Reading> = Vec::new();
                let mut seen: Vec<(&Part, usize)> = Vec::new();
                let kit = panel.desk.kit.as_deref();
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
                    let bind = p.binding.as_deref();
                    if p.source == Source::Selection && bind.is_some_and(Progress::trophies) {
                        r.index = trophies.clone();
                    }
                    if let Some(b) = bind
                        && p.source == Source::Media
                        && !b.png.is_empty()
                    {
                        let hash = fnv1a_64(b.png.as_bytes());
                        r.graphic_hash = Some(hash);
                        if !cached_pngs.contains(&hash) {
                            r.graphic = irori_packs::scenes::widget_png(&b.png).map(|bytes| {
                                Arc::new(gpui_kit::Image::from_bytes(
                                    gpui_kit::ImageFormat::Png,
                                    bytes,
                                ))
                            });
                        }
                    }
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
                    if p.source == Source::Extension {
                        r.missing = provider.is_none();
                        if let Some(e) = provider
                            && bind.is_some_and(|b| b.series)
                        {
                            r.series = e.series.clone();
                            r.metric = e.metric;
                            r.caption = e.caption.clone();
                        }
                    }
                    let query = bind.and_then(|b| b.query.as_ref());
                    if let Some(q) = query {
                        if !q.resolved(kit) {
                            r.missing = true;
                            values.push(r);
                            continue;
                        }
                        if let Some(previous) = seen
                            .iter()
                            .find(|(part, _)| same_query(p, part))
                            .and_then(|(_, i)| values.get(*i))
                        {
                            values.push(previous.clone());
                            continue;
                        }
                        seen.push((p, index));
                    }
                    scan::Projection {
                        user: &user,
                        games: &games,
                        cats: &cats,
                        trophies: trophies.as_deref(),
                        kit,
                        now,
                        seed: seed.wrapping_add(index as u64),
                    }
                    .run(p, provider, &mut r);
                    values.push(r);
                }
                values
            })
            .await
            .unwrap_or_default()
        });
        self.load = Some(cx.spawn(async move |this, cx| {
            let Some(mut result) = task.abort_on_drop().await else {
                return;
            };
            if let Err(err) = this.update(cx, |s, cx| {
                // Reuse cached `Arc<Image>` handles by content hash so repeated
                // refreshes never leak fresh `Image` IDs into GPUI's global table.
                let mut active_hashes = std::collections::HashSet::new();
                for r in &mut result {
                    if let Some(hash) = r.graphic_hash {
                        active_hashes.insert(hash);
                        if let Some(cached) = s.png_cache.get(&hash) {
                            r.graphic = Some(Arc::clone(cached));
                        } else if let Some(img) = r.graphic.as_ref()
                            && s.png_cache.len() < MAX_INLINE_PNG_CACHE
                        {
                            s.png_cache.insert(hash, Arc::clone(img));
                        }
                    }
                }
                let stale: Vec<u64> = s
                    .png_cache
                    .keys()
                    .copied()
                    .filter(|h| !active_hashes.contains(h))
                    .collect();
                for hash in stale {
                    if let Some(old) = s.png_cache.remove(&hash) {
                        drop_cached_image(old, cx);
                    }
                }
                // Retire the focus when the selected game disappears, e.g. on hide.
                if let Some(old) = s.selected.take() {
                    let id = old.id();
                    s.selected = result
                        .iter()
                        .flat_map(|r| r.games.iter())
                        .find(|g| g.id() == id)
                        .cloned();
                }
                s.values = Arc::new(result);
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
