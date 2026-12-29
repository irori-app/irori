use irori_core::{GameId, Paths, ReviewScores, json_store};
use serde::Deserialize;
/// Live progress tick emitted by a bulk review search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreFetchProgress {
    pub fetched: usize,
    pub total: usize,
    pub found: usize,
}

/// Final summary of a bulk review search run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreFetchReport {
    pub attempted: usize,
    pub attempted_ids: Vec<GameId>,
    pub found: usize,
    pub cancelled: bool,
    pub offline: bool,
}

#[derive(Deserialize)]
struct CachedSteamScore {
    metacritic: Option<u8>,
}

/// Read a cached Steam store page's Metacritic score from `<cache>/steam-details/`
/// without touching the network.
pub async fn cached_steam_metacritic(app: u32, preferred_lang: &str) -> Option<u8> {
    let dir = Paths::get().cache.join("steam-details");
    let preferred = irori_core::paths::sanitize(preferred_lang);
    let candidates: Vec<std::path::PathBuf> = if preferred == "english" {
        vec![dir.join(format!("{app}-english.json"))]
    } else {
        vec![
            dir.join(format!("{app}-{preferred}.json")),
            dir.join(format!("{app}-english.json")),
        ]
    };
    irori_core::task::spawn_blocking(move || {
        for path in candidates {
            if let Ok(Some(page)) = json_store::read::<CachedSteamScore>(&path)
                && let Some(score) = page.metacritic.and_then(ReviewScores::normalize)
            {
                return Some(score);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}
