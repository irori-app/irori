//! Local projections for mediated extension calls. Only game-scoped data may
//! cross the worker boundary. All methods here run on the blocking pool.
use crate::{LibrarySnapshot, UserData, UserDataService};
use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{GameId, GameInfo, Runner};
use irori_file_achievements::index::Unlock;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

mod collections;
pub mod downloads;
mod history;
pub use history::{history_page, merge_history};

/// Only achievement storage is asynchronous and owned by the caller.
pub enum Operation {
    Reply(Value),
    History {
        key: String,
        start: usize,
        count: usize,
    },
    Import(GameId, Vec<Unlock>),
}

pub fn execute(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    source: &str,
    method: &str,
    params: Value,
    hash: fn(&[u8]) -> String,
    running: impl FnOnce(&GameId) -> bool,
) -> Result<Operation> {
    let user = userdata.snapshot();
    if method == "host.library.list" {
        let query: Window = serde_json::from_value(params)?;
        let (start, count) = query.bounds()?;
        let mut total = 0;
        let mut items = Vec::new();
        for game in lib.games.iter().filter(|game| visible(game, &user)) {
            if total >= start && items.len() < count {
                items.push(project(game, &user));
            }
            total += 1;
        }
        return Ok(Operation::Reply(json!({"items":items,"total":total})));
    }
    let key = params["key"].as_str().context("game required")?;
    let (runner, app) = key.split_once(':').context("game required")?;
    let id = GameId::new(Runner::from_id(runner).context("invalid game")?, app);
    let game = lib
        .entry_of(&id)
        .filter(|game| game.key_str().as_str() == key && visible(game, &user))
        .context("unavailable game")?;

    let value = match method {
        "host.library.get" => {
            ensure!(
                params.as_object().is_some_and(|args| args.len() == 1),
                "unexpected parameter"
            );
            project(game, &user)
        }
        "host.library.update" => {
            let edit: Edit = serde_json::from_value(params)?;
            edit.check()?;
            edit.commit(userdata, &id)?
        }
        "host.collections.list" => collections::list(&user, key, params.clone())?,
        "host.collections.update" => collections::update(userdata, &id, params)?,
        "host.sessions.list" => history::sessions(&id, params)?,
        "host.sessions.add" => {
            ensure!(!running(&id), "game is running");
            history::add(userdata, source, &id, params, hash)?
        }
        "host.achievements.list" => {
            let (start, count) = serde_json::from_value::<Window>(params)?.bounds()?;
            return Ok(Operation::History {
                key: id.key(),
                start,
                count,
            });
        }
        "host.achievements.import" => {
            ensure!(!running(&id), "game is running");
            return history::import(id, source, params);
        }
        _ => bail!("unsupported operation"),
    };
    Ok(Operation::Reply(value))
}

// A sideload can use a path as an identifier. Such entries cannot safely
// round-trip through an untrusted extension.
fn safe_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 256
        && !key.contains(['/', '\\', '?', '#', '@'])
        && !key.chars().any(char::is_control)
}
pub(super) fn visible(game: &GameInfo, user: &UserData) -> bool {
    !game.is_dlc
        && safe_key(&game.app_name)
        && !user.hidden.contains(game.key_str().as_str())
        && !user.removed.contains_key(game.key_str().as_str())
}

// Old local metadata can contain a path or a signed URL as a fallback label.
fn safe_text(text: &str, limit: usize) -> String {
    let label = text.trim();
    if label.starts_with(['/', '~'])
        || label.contains('\\')
        || label.contains("://")
        || label.contains(":/")
        || label.contains("/home/")
        || label.contains("/Users/")
    {
        return String::new();
    }
    label
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

fn project(game: &GameInfo, user: &UserData) -> Value {
    let key = game.key_str();
    let key = key.as_str();
    json!({
        "key":key,
        "app_name":game.app_name,
        "runner":game.runner_ref().id(),
        "title":safe_text(&game.title,240),
        "installed":game.is_installed,
        "is_installed":game.is_installed,
        "playtime_mins":user.playtime.get(key).map_or(0,|p|p.total_minutes),
        "favourite":user.favourites.contains(key),
        "rating":user.ratings.get(key)
    })
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Window {
    offset: usize,
    limit: Option<usize>,
    #[serde(rename = "key")]
    _key: Option<String>,
}
impl Window {
    fn bounds(&self) -> Result<(usize, usize)> {
        let limit = self.limit.unwrap_or(50);
        ensure!(
            (1..=100).contains(&limit) && self.offset <= 1_000_000,
            "invalid window"
        );
        Ok((self.offset, limit))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    key: String,
    favourite: Option<bool>,
    rating: Option<u8>,
}

impl Edit {
    fn check(&self) -> Result<()> {
        ensure!(
            self.favourite.is_some() || self.rating.is_some(),
            "empty update"
        );
        ensure!(
            self.rating.is_none_or(|n| n <= crate::userdata::MAX_RATING),
            "invalid rating"
        );
        Ok(())
    }
    fn commit(self, userdata: &UserDataService, id: &GameId) -> Result<Value> {
        let mut changed = false;
        let mut allowed = false;
        userdata.update_if(Some(id), |data| {
            if data.hidden.contains(&self.key) || data.removed.contains_key(&self.key) {
                return false;
            }
            allowed = true;
            if let Some(on) = self.favourite {
                changed = if on {
                    data.favourites.insert(self.key.clone())
                } else {
                    data.favourites.remove(&self.key)
                };
            }
            if let Some(stars) = self.rating {
                changed |= if stars == 0 {
                    data.ratings.remove(&self.key).is_some()
                } else {
                    data.ratings.insert(self.key.clone(), stars) != Some(stars)
                };
            }
            changed
        });
        ensure!(allowed, "unavailable game");
        Ok(json!({"changed":changed}))
    }
}

#[cfg(test)]
mod tests;
