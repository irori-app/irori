//! Minimal critic-only IGDB queries. Only integer IDs enter the query string.
use anyhow::{Result, ensure};
use irori_core::{GameInfo, ReviewScores, Runner};
use serde::Deserialize;
use std::collections::HashMap;

pub const BATCH_SIZE: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Game(u64),
    Steam(u32),
    Gog(u64),
}

impl Key {
    pub fn for_game(game: &GameInfo, pin: &str, steam: Option<u32>) -> Option<Self> {
        if !pin.is_empty() {
            return pin.parse().ok().filter(|n| *n != 0).map(Self::Game);
        }
        if game.runner() == Runner::Gog
            && let Ok(n @ 1..) = game.app_name.parse()
        {
            return Some(Self::Gog(n));
        }
        steam.filter(|n| *n != 0).map(Self::Steam)
    }

    pub(crate) fn source(self) -> u8 {
        match self {
            Self::Game(_) => 0,
            Self::Steam(_) => 1,
            Self::Gog(_) => 5,
        }
    }
    fn id(self) -> u64 {
        match self {
            Self::Game(id) | Self::Gog(id) => id,
            Self::Steam(id) => id.into(),
        }
    }
}

pub type Results = HashMap<Key, ReviewScores>;
pub struct Query {
    pub endpoint: &'static str,
    pub body: String,
    requested: HashMap<u64, Key>,
}

#[derive(Deserialize)]
struct Critic {
    id: u64,
    aggregated_rating: Option<f64>,
    aggregated_rating_count: Option<u32>,
}

#[derive(Deserialize)]
struct External {
    uid: String,
    game: Critic,
}

impl Query {
    pub fn new(keys: &[Key]) -> Result<Self> {
        ensure!(
            !keys.is_empty() && keys.len() <= BATCH_SIZE,
            "invalid IGDB batch length"
        );
        let source = keys.first().map(|k| k.source()).unwrap_or_default();
        ensure!(
            keys.iter().all(|k| k.id() > 0 && k.source() == source),
            "mixed or invalid IGDB IDs"
        );
        let requested = keys.iter().map(|k| (k.id(), *k)).collect();
        let ids = keys
            .iter()
            .map(|k| {
                if source == 0 {
                    k.id().to_string()
                } else {
                    format!("\"{}\"", k.id())
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let (endpoint, body) = if source == 0 {
            (
                "games",
                format!(
                    "fields id,aggregated_rating,aggregated_rating_count; where id = ({ids}); limit 500;"
                ),
            )
        } else {
            (
                "external_games",
                format!(
                    "fields uid,game.id,game.aggregated_rating,game.aggregated_rating_count; where external_game_source = {source} & uid = ({ids}); limit 500;"
                ),
            )
        };
        Ok(Self {
            endpoint,
            body,
            requested,
        })
    }

    pub fn parse(&self, bytes: &[u8]) -> Result<Results> {
        let rows: Vec<(u64, Critic)> = if self.endpoint == "games" {
            serde_json::from_slice::<Vec<Critic>>(bytes)?
                .into_iter()
                .map(|c| (c.id, c))
                .collect()
        } else {
            let rows: Vec<External> = serde_json::from_slice(bytes)?;
            ensure!(rows.len() < 500, "possibly truncated IGDB mapping");
            rows.into_iter()
                .filter_map(|r| Some((r.uid.parse().ok()?, r.game)))
                .collect()
        };
        let mut unique = HashMap::new();
        for (id, game) in rows {
            let Some(&key) = self.requested.get(&id) else {
                continue;
            };
            let igdb = game
                .aggregated_rating
                .filter(|v| {
                    (1.0..=100.0).contains(v) && game.aggregated_rating_count.unwrap_or(0) > 0
                })
                .map(|v| v.round() as u8);
            let pair = (game.id, igdb);
            unique
                .entry(key)
                .and_modify(|old| {
                    if *old != Some(pair) {
                        *old = None;
                    }
                })
                .or_insert(Some(pair));
        }
        Ok(unique
            .into_iter()
            .filter_map(|(key, value)| {
                let (id, igdb) = value?;
                (id > 0).then_some((
                    key,
                    ReviewScores {
                        igdb,
                        ..Default::default()
                    },
                ))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_by_uid_not_position_and_rejects_mixed_or_oversized_batches() {
        let q = Query::new(&[Key::Gog(21), Key::Gog(15)]).unwrap();
        assert!(q.body.contains("external_game_source = 5"));
        assert_eq!(q.endpoint, "external_games");
        let scores=q.parse(br#"[{"uid":"10","game":{"id":1,"aggregated_rating":98,"aggregated_rating_count":10}},
          {"uid":"15","game":{"id":3,"aggregated_rating":84.51,"aggregated_rating_count":4}},
          {"uid":"21","game":{"id":2,"rating":72,"aggregated_rating":93,"aggregated_rating_count":0}}]"#).unwrap();
        assert_eq!(scores.len(), 2);
        assert_eq!(scores[&Key::Gog(15)].igdb, Some(85));
        assert_eq!(scores[&Key::Gog(21)].igdb, None);
        assert!(Query::new(&[Key::Gog(1), Key::Steam(1)]).is_err());
        assert!(Query::new(&[Key::Game(1); BATCH_SIZE + 1]).is_err());
        assert!(Query::new(&[]).is_err());
        assert!(Query::new(&[Key::Game(0)]).is_err());
    }
    #[test]
    fn pinned_game_uses_critic_average_and_never_player_rating() {
        let q = Query::new(&[Key::Game(50), Key::Game(20)]).unwrap();
        assert_eq!(q.endpoint, "games");
        let scores=q.parse(br#"[{"id":20,"rating":80},{"id":50,"aggregated_rating":93.9,"aggregated_rating_count":1}]"#).unwrap();
        assert_eq!(scores[&Key::Game(20)].igdb, None);
        assert_eq!(scores[&Key::Game(50)].igdb, Some(94));
    }
    #[test]
    fn ambiguous_expansion_is_unmatched_and_invalid_shape_is_an_error() {
        let q = Query::new(&[Key::Steam(1)]).unwrap();
        assert!(
            q.parse(br#"[{"uid":"1","game":{"id":1}},{"uid":"1","game":{"id":2}}]"#)
                .unwrap()
                .is_empty()
        );
        assert!(q.parse(br#"[{"uid":"1","game":1}]"#).is_err());
    }
}
