//! Local, deterministic Press suggestions. Never send library or reading history to publishers.
use super::gaming_cards::{contains_whole_phrase, pick_bento_articles};
use super::widgets::{dropdown_btn, eid, menu_item};
use super::*;
use gpui_kit::component::menu::DropdownMenu as _;

use irori_core::GameId;
use irori_services_discover::{FeedArticle, PressPreferences};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Ranking {
    scores: HashMap<String, i32>,
    reasons: HashMap<String, u8>,
    topics: HashMap<String, String>,
    words: HashMap<String, Vec<String>>,
}
fn keywords(title: &str) -> Vec<String> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| {
            s.len() >= 4
                && !matches!(
                    *s,
                    "this"
                        | "that"
                        | "with"
                        | "from"
                        | "what"
                        | "have"
                        | "game"
                        | "games"
                        | "after"
                        | "they"
                        | "their"
                        | "just"
                        | "will"
                        | "your"
                        | "more"
                        | "about"
                        | "here"
                        | "into"
                        | "best"
                        | "update"
                        | "patch"
                        | "trailer"
                        | "notes"
                        | "first"
                        | "release"
                        | "than"
                        | "steam"
                        | "news"
                        | "week"
                        | "when"
                        | "next"
                        | "free"
                        | "launch"
                        | "year"
                        | "only"
                )
        })
        .take(12)
        .map(str::to_owned)
        .collect()
}
fn franchise(title: &str) -> Option<String> {
    let t = title.split([':', '™', '®']).next()?.trim().to_lowercase();
    let mut parts = t.split_whitespace().collect::<Vec<_>>();
    if parts.last().is_some_and(|s| {
        s.parse::<u32>().is_ok()
            || matches!(
                *s,
                "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x"
            )
    }) {
        parts.pop();
    }
    let stem = parts.join(" ");
    (stem.len() >= 7 && (parts.len() >= 2 || stem.len() >= 8) && stem != title.to_lowercase())
        .then_some(stem)
}
fn recent(s: &str, now: u64) -> bool {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp())
        .or_else(|| s.parse().ok())
        .and_then(|v| u64::try_from(v).ok())
        .is_some_and(|t| t <= now && now - t <= 7 * 86400)
}
impl Ranking {
    pub(super) fn build(
        articles: &[FeedArticle],
        hits: &HashMap<String, (GameId, String)>,
        cx: &App,
    ) -> Self {
        let mut out = Self::default();
        let now = now_unix();
        let lib = models(cx).library.read(cx);
        let mut families = HashSet::new();
        let mut minutes = HashMap::<GameId, u64>::new();
        let mut signals = HashMap::<GameId, (bool, bool, bool)>::new();
        for game in lib
            .snapshot
            .all_games()
            .filter(|g| !g.is_dlc && !lib.is_hidden(&g.id()))
        {
            let id = game.id();
            let key = lib
                .snapshot
                .entry_of(&id)
                .map_or_else(|| id.clone(), |g| g.id());
            *minutes.entry(key.clone()).or_default() += lib.playtime_minutes(&id);
            let sig = signals.entry(key).or_default();
            sig.0 |= lib.last_played(&id).is_some_and(|d| recent(d, now));
            sig.1 |= lib.user.favourites.contains(&id.key());
            sig.2 |= game.is_installed;
            if let Some(family) = franchise(&game.title) {
                families.insert(family);
            }
        }
        let mut top = minutes
            .values()
            .filter(|&&t| t > 0)
            .copied()
            .collect::<Vec<_>>();
        top.sort_unstable_by_key(|&m| Reverse(m));
        let threshold = top.iter().take(10).next_back().copied().unwrap_or(u64::MAX);
        for a in articles {
            let title = a.title.to_lowercase();
            let mut score = 0;
            if let Some((id, name)) = hits.get(&a.id) {
                let key = lib
                    .snapshot
                    .entry_of(id)
                    .map_or_else(|| id.clone(), |g| g.id());
                let (played, fav, installed) = signals.get(&key).copied().unwrap_or_default();
                score += 10
                    + 40 * i32::from(played)
                    + 35 * i32::from(fav)
                    + 20 * i32::from(installed)
                    + 30 * i32::from(minutes.get(&key).is_some_and(|m| *m >= threshold));
                out.reasons.insert(
                    a.id.clone(),
                    if played {
                        2
                    } else if fav {
                        1
                    } else {
                        0
                    },
                );
                out.topics.insert(a.id.clone(), name.to_lowercase());
            } else if let Some(f) = families
                .iter()
                .filter(|f| contains_whole_phrase(&title, f))
                .max_by_key(|f| (f.len(), f.as_str()))
            {
                score += 15;
                out.topics.insert(a.id.clone(), f.clone());
            } else if [
                "box office",
                "movie",
                "film",
                "tv series",
                "avengers",
                "netflix",
                "season finale",
                "christmas masterpiece",
            ]
            .iter()
            .any(|term| contains_whole_phrase(&title, term))
            {
                score -= 50;
            }
            out.scores.insert(a.id.clone(), score);
            out.words.insert(a.id.clone(), keywords(&title));
        }
        out
    }

    pub(super) fn reason(&self, id: &str) -> Option<SharedString> {
        self.reasons.get(id).map(|&r| match r {
            2 => t("manage.news.personal.recent"),
            1 => t("manage.news.personal.favorite"),
            _ => t("manage.news.releases.in_library"),
        })
    }
    fn keys(&self, a: &FeedArticle) -> Vec<String> {
        if let Some(g) = self.topics.get(&a.id) {
            return vec![format!("game:{g}")];
        }
        let mut words = self.words.get(&a.id).cloned().unwrap_or_default();
        words.truncate(4);
        if words.is_empty() {
            words.push(format!("source:{}", a.source_id));
        }
        words
    }
    fn score(&self, a: &FeedArticle, p: &PressPreferences, now: u64) -> i32 {
        let age = now.saturating_sub(a.published_at) / 3600;
        let feedback = self
            .keys(a)
            .iter()
            .filter_map(|key| p.interests.get(key))
            .sum::<i32>()
            .clamp(-75, 75);
        self.scores.get(&a.id).copied().unwrap_or(0)
            + feedback
            + 5 * i32::from(a.image_url.is_some())
            + 20 * i32::from(age < 12)
            - 40 * i32::from(p.read.contains(&a.id))
            - i32::try_from((age / 4).min(150)).unwrap_or(150)
    }
    pub(super) fn related(&self, a: &FeedArticle, b: &FeedArticle) -> bool {
        if self
            .topics
            .get(&a.id)
            .is_some_and(|t| Some(t) == self.topics.get(&b.id))
        {
            return true;
        }
        self.words
            .get(&a.id)
            .zip(self.words.get(&b.id))
            .is_some_and(|(x, y)| x.iter().filter(|w| y.contains(w)).take(2).count() >= 2)
    }
    pub(super) fn visible(&self, a: &FeedArticle, p: &PressPreferences) -> bool {
        !p.hidden.contains(&a.id)
            && !p.muted_sources.contains(&a.source_id)
            && !self
                .topics
                .get(&a.id)
                .is_some_and(|g| p.muted_games.contains(g))
    }
    pub(super) fn order(
        &self,
        articles: &[FeedArticle],
        p: &PressPreferences,
        ids: &mut Vec<usize>,
        browse: bool,
    ) {
        ids.retain(|&i| articles.get(i).is_some_and(|a| self.visible(a, p)));
        if !browse || p.latest {
            return;
        }
        let now = now_unix();
        ids.sort_by_cached_key(|&i| Reverse(articles.get(i).map(|a| self.score(a, p, now))));
        diversify(articles, ids);
    }
    pub(super) fn highlights(
        &self,
        articles: &[FeedArticle],
        ids: &[usize],
        hits: &HashMap<String, (GameId, String)>,
        p: &PressPreferences,
        now: u64,
    ) -> Option<(usize, Vec<usize>)> {
        if p.latest || self.scores.is_empty() {
            return pick_bento_articles(articles, ids, hits, now);
        }
        if ids.len() < 4 {
            return None;
        }
        let mut chosen = Vec::new();
        for slot in 0..3 {
            let mut best = None;
            for &i in ids {
                if chosen.contains(&i) {
                    continue;
                }
                let Some(a) = articles.get(i) else { continue };
                let mut rank = self.score(a, p, now);
                if slot == 0 && a.image_url.is_none() {
                    rank -= 35;
                }
                if slot == 2 && !self.topics.contains_key(&a.id) {
                    rank += 65;
                }
                for &idx in &chosen {
                    if let Some(b) = articles.get(idx) {
                        rank -= 60 * i32::from(self.related(a, b))
                            + 18 * i32::from(a.source_id == b.source_id);
                    }
                }
                if best.is_none_or(|(v, _)| rank > v) {
                    best = Some((rank, i));
                }
            }
            chosen.push(best?.1);
        }
        Some((chosen.remove(0), chosen))
    }
}

#[derive(Clone, Copy)]
enum Action {
    More,
    Less,
    Hide,
    Game,
    Source,
}
impl NewsSection {
    pub(super) fn press_sort(&self, cx: &mut Context<Self>) -> AnyElement {
        let latest = self.gaming.prefs.latest;
        let view = cx.entity().downgrade();
        let label = |v| {
            if v {
                t("manage.news.gaming.latest_stories")
            } else {
                t("manage.news.personal.for_you")
            }
        };
        dropdown_btn("press-sort", IconName::Newspaper, label(latest))
            .debug_selector(|| "press-sort".into())
            .dropdown_menu(move |mut menu, _, _| {
                for option in [false, true] {
                    menu = menu.item(menu_item(
                        label(option),
                        None,
                        Some(latest == option),
                        &view,
                        move |this, _, cx| {
                            Arc::make_mut(&mut this.gaming.prefs).latest = option;
                            this.preferences_changed(cx);
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn preferences_changed(&mut self, cx: &mut Context<Self>) {
        self.gaming.invalidate_order();
        self.gaming.reset_pagination();
        self.save_news(cx);
        cx.notify();
    }
    pub(super) fn story_menu(&self, a: &FeedArticle, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let article = a.clone();
        let game = self.gaming.relevance.topics.get(&a.id).cloned();
        div()
            .absolute()
            .top_1()
            .right_1()
            .occlude()
            .child(
                icon_btn(
                    eid(format!("press-menu-{}", a.id)),
                    IconName::Ellipsis,
                    t("manage.news.personal.options"),
                )
                .debug_selector(|| "press-card-more".into())
                .dropdown_menu(move |mut menu, _, _| {
                    for (label, action) in [
                        (t("manage.news.personal.more"), Action::More),
                        (t("manage.news.personal.less"), Action::Less),
                        (t("manage.news.personal.hide"), Action::Hide),
                        (t("manage.news.personal.game"), Action::Game),
                        (t("manage.news.personal.source"), Action::Source),
                    ] {
                        if matches!(action, Action::Game) && game.is_none() {
                            continue;
                        }
                        let a = article.clone();
                        let topic = game.clone();
                        menu =
                            menu.item(menu_item(label, None, None, &view, move |this, _, cx| {
                                let keys = this.gaming.relevance.keys(&a);
                                let prefs = Arc::make_mut(&mut this.gaming.prefs);
                                match action {
                                    Action::Hide => {
                                        prefs.hidden.push(a.id.clone());
                                        if prefs.hidden.len() > 500 {
                                            prefs.hidden.remove(0);
                                        }
                                    }
                                    Action::Source => {
                                        prefs.muted_sources.insert(a.source_id.clone());
                                        this.gaming.selected_source = None;
                                    }
                                    Action::Game => {
                                        if let Some(name) = topic.clone() {
                                            prefs.muted_games.insert(name);
                                        }
                                    }
                                    Action::More | Action::Less => {
                                        for key in keys {
                                            let weight = prefs.interests.entry(key).or_default();
                                            *weight = (*weight
                                                + if matches!(action, Action::More) {
                                                    25
                                                } else {
                                                    -25
                                                })
                                            .clamp(-75, 75);
                                        }
                                    }
                                }
                                this.preferences_changed(cx);
                            }));
                    }
                    menu
                }),
            )
            .into_any_element()
    }
}

pub(super) fn diversify(articles: &[FeedArticle], ids: &mut [usize]) {
    for pos in 2..ids.len() {
        let src = |i: &usize| articles.get(*i).map(|a| &a.source_id);
        let Some(first) = ids.get(pos - 2).and_then(src) else {
            continue;
        };
        if ids.get(pos - 1).and_then(src) != Some(first)
            || ids.get(pos).and_then(src) != Some(first)
        {
            continue;
        }
        if let Some(rest) = ids.get_mut(pos..)
            && let Some(j) = rest.iter().position(|i| src(i) != Some(first))
            && let Some(range) = rest.get_mut(..=j)
        {
            range.rotate_right(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_interests_deduplicate_the_lead_and_mix_sources() {
        let now = now_unix();
        let articles: Vec<_> = (0..7)
            .map(|i| FeedArticle {
                id: i.to_string(),
                title: format!("Item {i}"),
                source_id: if i < 4 { "a".into() } else { i.to_string() },
                published_at: now,
                image_url: Some("art".into()),
                ..Default::default()
            })
            .collect();
        let mut r = Ranking::default();
        for i in [1, 2] {
            r.topics.insert(i.to_string(), "orbit".into());
            r.scores.insert(i.to_string(), 50);
        }
        r.scores.insert("6".into(), 35);
        let mut p = PressPreferences::default();
        let mut ids = (0..7).collect();
        r.order(&articles, &p, &mut ids, true);
        assert_eq!(ids[0], 1);
        let (lead, side) = r
            .highlights(&articles, &ids, &HashMap::new(), &p, now)
            .unwrap();
        assert_eq!(lead, 1);
        assert_eq!(side[0], 6);
        assert!(!side.contains(&2));
        p.muted_games.insert("orbit".into());
        p.hidden.push("4".into());
        p.muted_sources.insert("5".into());
        p.latest = true;
        let mut ids = (0..7).collect();
        r.order(&articles, &p, &mut ids, true);
        assert_eq!(ids, vec![0, 3, 6]);
        let mut all = (0..7).collect::<Vec<_>>();
        diversify(&articles, &mut all);
        assert_eq!(&all[..3], &[0, 1, 4]);
    }

    #[test]
    fn franchises_require_distinctive_names() {
        assert_eq!(franchise("Cyberpunk 2077").as_deref(), Some("cyberpunk"));
        assert_eq!(
            franchise("Red Dead Redemption II").as_deref(),
            Some("red dead redemption")
        );
        assert!(franchise("It Takes Two").is_none());
        assert!(franchise("X III").is_none());
    }
}
