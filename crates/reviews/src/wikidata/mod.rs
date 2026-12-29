//! A public index independent of the user's library. Match locally, primarily
//! by store ID. P459 distinguishes the OpenCritic average from recommendations.
use super::{Duration, GameInfo, HashMap, Paths, ReviewScores, json_store, unix_now};
use anyhow::{Result, ensure};
use irori_core::{Runner, task::spawn_blocking};
use serde::{Deserialize, Serialize};
use std::path::Path;

const TTL: u64 = 7 * 86400;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const QUERY: &str = include_str!("scores.rq");

#[derive(Deserialize)]
struct Response {
    results: Rows,
}
#[derive(Deserialize)]
struct Rows {
    bindings: Vec<HashMap<String, Binding>>,
}
#[derive(Deserialize)]
struct Binding {
    value: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Index {
    fetched: u64,
    // None denotes a collision. Never pick a game by response order.
    keys: HashMap<String, Option<u64>>,
    games: HashMap<u64, Game>,
}

#[derive(Default, Serialize, Deserialize)]
struct Game {
    scores: ReviewScores,
    stores: Vec<String>,
}

#[derive(Default)]
struct Latest {
    at: String,
    score: Option<u8>,
    seen: bool,
}
impl Latest {
    fn offer(&mut self, at: &str, score: u8) {
        if !self.seen || at > self.at.as_str() {
            self.at = at.to_owned();
            self.score = Some(score);
            self.seen = true;
        } else if at == self.at && self.score != Some(score) {
            self.score = None;
        }
    }
}

pub(crate) fn epic_slug(g: &GameInfo) -> Option<&str> {
    let url = g
        .store_url
        .as_deref()?
        .strip_prefix("https://store.epicgames.com/")?;
    let (_, slug) = url.split_once("/p/")?;
    let slug = slug.split(['?', '#']).next()?.trim_end_matches('/');
    (!slug.is_empty() && !slug.contains('/')).then_some(slug)
}

fn name_key(name: &str, year: u32) -> Option<String> {
    let folded = crate::title_match::fold_words(name).join(" ");
    (!folded.is_empty() && (1970..=2100).contains(&year)).then(|| format!("name:{year}:{folded}"))
}

impl Index {
    pub fn parse(bytes: &[u8], fetched: u64) -> Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "Oversize Wikidata response");
        let response: Response = serde_json::from_slice(bytes)?;
        let mut index = Self {
            fetched,
            ..Default::default()
        };
        let mut latest: HashMap<u64, (Latest, Latest)> = HashMap::new();
        for row in response.results.bindings {
            let get = |k: &str| row.get(k).map(|b| b.value.as_str()).unwrap_or("");
            let Some(id) = get("item")
                .rsplit_once("/Q")
                .and_then(|(_, q)| q.parse::<u64>().ok())
            else {
                continue;
            };
            let Some(n) = get("score")
                .strip_suffix("/100")
                .and_then(ReviewScores::parse_score)
            else {
                continue;
            };
            let pair = latest.entry(id).or_default();
            match get("source") {
                "mc" => pair.0.offer(get("at"), n),
                "oc" => pair.1.offer(get("at"), n),
                _ => continue,
            }
            let game = index.games.entry(id).or_default();
            let mut insert = |key: String| {
                index
                    .keys
                    .entry(key)
                    .and_modify(|prev| {
                        if *prev != Some(id) {
                            *prev = None
                        }
                    })
                    .or_insert(Some(id));
            };
            for kind in ["steam", "gog", "ms", "epic", "igdb"] {
                let value = get(kind);
                if !value.is_empty() {
                    let key = format!("{kind}:{}", value.to_ascii_lowercase());
                    if !game.stores.contains(&key) {
                        game.stores.push(key.clone());
                    }
                    insert(key);
                }
            }
            if let Some(year) = get("release").get(..4).and_then(|y| y.parse().ok())
                && let Some(key) = name_key(get("name"), year)
            {
                insert(key);
            }
        }
        for (id, game) in &mut index.games {
            if let Some((mc, oc)) = latest.get(id) {
                game.scores.metacritic = mc.score;
                game.scores.opencritic = oc.score;
            }
        }
        ensure!(!index.keys.is_empty(), "Empty Wikidata critic index");
        Ok(index)
    }

    pub fn lookup(
        &self,
        g: &GameInfo,
        steam: Option<u32>,
        year: Option<u32>,
        pin: Option<u64>,
    ) -> Option<ReviewScores> {
        let mut ids = Vec::new();
        match g.runner() {
            Runner::Gog => ids.push(format!("gog:{}", g.app_name)),
            Runner::Xbox => ids.push(format!("ms:{}", g.app_name.to_ascii_lowercase())),
            Runner::Legendary => {
                // Irori also synthesizes legacy /store/product/ URLs from titles.
                // Those are guesses and are deliberately excluded.
                if let Some(slug) = epic_slug(g) {
                    ids.push(format!("epic:{}", slug.to_ascii_lowercase()));
                }
            }
            _ => {}
        }
        if let Some(app) = steam {
            ids.push(format!("steam:{app}"));
        }
        if let Some(id) = pin {
            ids.push(format!("igdb:{id}"));
        }
        let mut matched = None;
        for key in &ids {
            if let Some(&value) = self.keys.get(key) {
                let id = value?;
                if matched.is_some_and(|m| m != id) {
                    return None;
                }
                matched = Some(id);
            }
        }
        let id = matched.or_else(|| {
            self.keys
                .get(&name_key(&g.title, year?)?)
                .copied()
                .flatten()
        })?;
        let game = self.games.get(&id)?;
        for key in ids {
            let (kind, _) = key.split_once(':')?;
            if game
                .stores
                .iter()
                .any(|s| s.split_once(':').is_some_and(|(k, _)| k == kind))
                && !game.stores.contains(&key)
            {
                return None;
            }
        }
        (!game.scores.is_empty()).then_some(game.scores)
    }
}

fn read(path: &Path) -> Option<Index> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES as u64 {
        return None;
    }
    json_store::read::<Index>(path)
        .ok()
        .flatten()
        .filter(|i| !i.keys.is_empty() && !i.games.is_empty() && i.fetched <= unix_now())
}

async fn download() -> Result<Index> {
    let mut response = irori_core::http::client_with_timeout(Duration::from_secs(15))
        .get("https://query-next.wikidata.org/sparql")
        .header(reqwest::header::ACCEPT, "application/sparql-results+json")
        .header(
            reqwest::header::USER_AGENT,
            concat!(
                "Irori/",
                env!("CARGO_PKG_VERSION"),
                " (https://github.com/irori-app/irori)"
            ),
        )
        .query(&[("query", QUERY)])
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= MAX_BYTES,
            "Oversize Wikidata response"
        );
        bytes.extend_from_slice(&chunk);
    }
    spawn_blocking(move || Index::parse(&bytes, unix_now())).await?
}

pub async fn load() -> Result<Index> {
    let path = Paths::get().cache.join("wikidata-critics-v1.json");
    let p = path.clone();
    let mut cached = spawn_blocking(move || read(&p)).await?;
    if let Some(index) = cached.take_if(|i| unix_now().saturating_sub(i.fetched) < TTL) {
        return Ok(index);
    }
    let fresh = match download().await {
        Ok(index) => index,
        Err(error) => return cached.ok_or(error),
    };
    spawn_blocking(move || {
        if let Err(error) = json_store::write_compact(&path, &fresh) {
            tracing::warn!("Saving Wikidata critic index: {error}");
        }
        fresh
    })
    .await
    .map_err(Into::into)
}

#[cfg(test)]
mod tests;
