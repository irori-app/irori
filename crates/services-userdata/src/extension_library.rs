//! Local projections and mutations for mediated extension calls. Only
//! scope-approved game data may cross the worker boundary. All methods here
//! run on the blocking pool.

use crate::{LibrarySnapshot, UserData, UserDataService};
use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{GameId, GameInfo, Runner};
use irori_file_achievements::index::Unlock;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) mod batch_undo;
pub mod bridge;
mod collections;
pub mod downloads;
mod history;
pub(crate) mod live_achievements;
mod query;
pub(crate) mod structure;

pub use history::{history_page, merge_history};
pub use live_achievements::get_set as achievement_set_view;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExtensionScopes {
    pub read_games: bool,
    pub read_playtime: bool,
    pub read_activity: bool,
    pub read_art: bool,
    pub read_notes: bool,
    pub read_paths: bool,
    pub read_hidden: bool,
    pub write_status: bool,
    pub write_categories: bool,
    pub write_structure: bool,
    pub write_metadata: bool,
    pub write_favourite: bool,
    pub write_rating: bool,
    pub write_notes: bool,
    pub write_achievements: bool,
    pub write_unlocks: bool,
    pub write_playtime: bool,
    pub write_hidden: bool,
}

impl ExtensionScopes {
    pub fn legacy_default() -> Self {
        Self {
            read_games: true,
            read_playtime: true,
            ..Default::default()
        }
    }
    pub fn from_bits(r: u16, w: u16) -> Self {
        Self {
            read_games: r & 1 != 0,
            read_playtime: r & 2 != 0,
            read_activity: r & 4 != 0,
            read_art: r & 8 != 0,
            read_notes: r & 16 != 0,
            read_paths: r & 32 != 0,
            read_hidden: r & 64 != 0,
            write_status: w & 1 != 0,
            write_categories: w & 2 != 0,
            write_structure: w & 4 != 0,
            write_metadata: w & 8 != 0,
            write_favourite: w & 16 != 0,
            write_rating: w & 32 != 0,
            write_notes: w & 64 != 0,
            write_achievements: w & 128 != 0,
            write_unlocks: w & 256 != 0,
            write_playtime: w & 512 != 0,
            write_hidden: w & 1024 != 0,
        }
    }
}

pub enum Operation {
    Reply(Value),
    History {
        key: String,
        start: usize,
        count: usize,
    },
    AchievementSet {
        key: String,
        source: Option<String>,
    },
    Import(GameId, Vec<Unlock>),
    LiveUnlock(
        GameId,
        usize,
        Vec<irori_core::Achievement>,
        Vec<irori_core::Achievement>,
        bool,
    ),
}

pub(crate) struct ScopedRequest<'a> {
    pub source: &'a str,
    pub scopes: &'a ExtensionScopes,
    pub method: &'a str,
    pub params: Value,
    pub hash: fn(&[u8]) -> String,
    pub running: &'a dyn Fn(&GameId) -> bool,
    pub selected_keys: &'a [String],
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
    let cell = std::cell::RefCell::new(Some(running));
    let scopes = ExtensionScopes::legacy_default();
    let check = |id: &GameId| cell.borrow_mut().take().is_some_and(|f| f(id));
    execute_scoped(
        userdata,
        lib,
        ScopedRequest {
            source,
            scopes: &scopes,
            method,
            params,
            hash,
            running: &check,
            selected_keys: &[],
        },
    )
}

pub(crate) fn execute_scoped(
    ud: &UserDataService,
    lib: &LibrarySnapshot,
    req: ScopedRequest<'_>,
) -> Result<Operation> {
    let ScopedRequest {
        source,
        scopes,
        method,
        params,
        hash,
        running,
        selected_keys,
    } = req;
    let user = ud.snapshot();
    let reply = |v: Value| Ok(Operation::Reply(v));
    match method {
        "host.library.list" => {
            let (start, count) = serde_json::from_value::<Window>(params)?.bounds()?;
            let (mut total, mut items) = (0, Vec::new());
            for g in lib
                .games
                .iter()
                .filter(|g| query::visible_with_scopes(g, &user, scopes, lib.hidden_locked))
            {
                if total >= start && items.len() < count {
                    items.push(project(g, &user));
                }
                total += 1;
            }
            return reply(json!({"items": items, "total": total}));
        }
        "host.library.query" => {
            ensure!(scopes.read_games, "missing library.read.games");
            return reply(query::query(lib, &user, scopes, params)?);
        }
        "host.library.selected" => {
            let keys: Vec<String> = selected_keys
                .iter()
                .filter(|k| {
                    batch_undo::parse_game_id(k)
                        .ok()
                        .and_then(|id| lib.entry_of(&id))
                        .is_some_and(|g| {
                            query::visible_with_scopes(g, &user, scopes, lib.hidden_locked)
                        })
                })
                .cloned()
                .collect();
            return reply(json!({ "keys": keys }));
        }
        "host.library.stats_period" => {
            return reply(query::stats_period(lib, &user, scopes, params)?);
        }
        "host.library.apply_batch" => {
            return reply(batch_undo::apply_batch(ud, lib, source, scopes, params)?);
        }
        "host.library.undo" => return reply(batch_undo::undo(ud, source, params)?),
        "host.library.undo_list" => {
            return reply(json!({ "entries": batch_undo::ExtensionUndoLedger::list(source)? }));
        }
        "host.categories.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::create_category(ud, source, params)?);
        }
        "host.categories.rename" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::rename_category(ud, source, params)?);
        }
        "host.categories.delete" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::delete_category(ud, source, params)?);
        }
        "host.smart_categories.list" => return reply(structure::list_smart_categories(ud)),
        "host.smart_categories.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::create_smart_category(ud, source, params)?);
        }
        "host.smart_categories.delete" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::delete_smart_category(ud, source, params)?);
        }
        "host.statuses.list" => return reply(structure::list_statuses()?),
        "host.statuses.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return reply(structure::create_status(source, params)?);
        }
        "host.sessions.add_batch" => {
            ensure!(scopes.write_playtime, "missing library.write.playtime");
            return reply(structure::add_sessions_batch(
                ud, lib, source, scopes, params, hash, running,
            )?);
        }
        "host.achievements.set_set" => {
            ensure!(
                scopes.write_achievements,
                "missing library.write.achievements"
            );
            return reply(live_achievements::set_set(ud, lib, source, scopes, params)?);
        }
        "host.achievements.update_live" => {
            ensure!(scopes.write_unlocks, "missing library.write.unlocks");
            let o = live_achievements::update_live(ud, lib, source, scopes, params)?;
            return Ok(Operation::LiveUnlock(
                o.id,
                o.updated_count,
                o.freshly_unlocked,
                o.announced,
                o.rate_limited,
            ));
        }
        _ => {}
    }

    let key = params["key"].as_str().context("game required")?;
    let (runner, app) = key.split_once(':').context("game required")?;
    let id = GameId::new(Runner::from_id(runner).context("invalid game")?, app);
    let game = lib
        .entry_of(&id)
        .filter(|g| {
            g.key_str().as_str() == key
                && query::visible_with_scopes(g, &user, scopes, lib.hidden_locked)
        })
        .context("unavailable game")?;

    let val = match method {
        "host.library.get" => {
            ensure!(
                params.as_object().is_some_and(|a| a.len() == 1),
                "unexpected parameter"
            );
            if scopes.read_activity
                || scopes.read_art
                || scopes.read_notes
                || scopes.read_paths
                || scopes.read_hidden
            {
                query::project_scoped(game, &user, scopes, lib.hidden_locked)
            } else {
                project(game, &user)
            }
        }
        "host.library.update" => {
            let e: Edit = serde_json::from_value(params)?;
            e.check()?;
            e.commit(ud, &id)?
        }
        "host.collections.list" | "host.categories.list" => {
            collections::list(&user, key, params.clone())?
        }
        "host.collections.update" | "host.categories.update" => {
            collections::update(ud, &id, params)?
        }
        "host.sessions.list" => history::sessions(&id, params)?,
        "host.sessions.add" => {
            ensure!(!running(&id), "game is running");
            history::add(ud, source, &id, params, hash)?
        }
        "host.achievements.list" => {
            let (start, count) = serde_json::from_value::<Window>(params)?.bounds()?;
            return Ok(Operation::History {
                key: id.key(),
                start,
                count,
            });
        }
        "host.achievements.get_set" => {
            let source = params
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_owned);
            return Ok(Operation::AchievementSet {
                key: id.key(),
                source,
            });
        }
        "host.achievements.import" => {
            ensure!(!running(&id), "game is running");
            return history::import(id, source, params);
        }
        _ => bail!("unsupported operation"),
    };
    reply(val)
}

pub(super) fn safe_key(key: &str) -> bool {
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

pub(crate) enum LaunchCommand {
    Start {
        id: GameId,
        key: String,
    },
    Stop {
        id: GameId,
        key: String,
    },
    Confirm {
        id: GameId,
        key: String,
        action: &'static str,
    },
}

pub(crate) fn parse_launch_command(
    method: &str,
    params: &Value,
    lib: &LibrarySnapshot,
    user: &UserData,
    can_hidden: bool,
) -> Result<LaunchCommand> {
    let key = params["key"]
        .as_str()
        .context("game key required")?
        .to_owned();
    let id = parse_visible_key(&key, lib, user, can_hidden)?;
    match method {
        "host.launch.start" => Ok(LaunchCommand::Start { id, key }),
        "host.launch.stop" => Ok(LaunchCommand::Stop { id, key }),
        "host.launch.install" => Ok(LaunchCommand::Confirm {
            id,
            key,
            action: "install",
        }),
        "host.launch.uninstall" => Ok(LaunchCommand::Confirm {
            id,
            key,
            action: "uninstall",
        }),
        _ => bail!("unsupported launch operation"),
    }
}

pub(crate) fn running_sessions_json<'a>(
    sessions: impl Iterator<Item = (&'a GameId, u64)>,
    lib: &LibrarySnapshot,
    user: &UserData,
    can_hidden: bool,
) -> Value {
    let running: Vec<Value> = sessions
        .filter(|(id, _)| downloads::shareable_with_hidden(id, lib, user, can_hidden))
        .map(|(id, elapsed)| json!({ "key": id.key(), "elapsed_secs": elapsed }))
        .collect();
    json!({ "running": running })
}

pub fn parse_visible_key(
    key: &str,
    lib: &LibrarySnapshot,
    user: &UserData,
    can_hidden: bool,
) -> Result<GameId> {
    let id = batch_undo::parse_game_id(key)?;
    ensure!(
        downloads::shareable_with_hidden(&id, lib, user, can_hidden),
        "unavailable game"
    );
    Ok(id)
}

pub(crate) type BatchEvents = (
    Vec<String>,
    Vec<String>,
    Vec<(String, Option<String>, Option<String>)>,
);

pub(crate) fn extract_batch_events(r: &Value) -> Option<BatchEvents> {
    if r["changed"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let strs = |k: &str| {
        r[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let status = r["status_changes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    Some((
                        s["key"].as_str()?.to_owned(),
                        s["from"].as_str().map(str::to_owned),
                        s["to"].as_str().map(str::to_owned),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Some((strs("touched_keys"), strs("changed_fields"), status))
}

pub(super) fn safe_text(text: &str, limit: usize) -> String {
    let l = text.trim();
    if l.starts_with(['/', '~'])
        || l.contains('\\')
        || l.contains("://")
        || l.contains(":/")
        || l.contains("/home/")
        || l.contains("/Users/")
    {
        return String::new();
    }
    l.chars().filter(|c| !c.is_control()).take(limit).collect()
}

fn project(game: &GameInfo, user: &UserData) -> Value {
    let k = game.key_str();
    let key = k.as_str();
    json!({
        "key": key, "app_name": game.app_name, "runner": game.runner_ref().id(),
        "title": safe_text(&game.title, 240), "installed": game.is_installed, "is_installed": game.is_installed,
        "playtime_mins": user.playtime.get(key).map_or(0, |p| p.total_minutes),
        "favourite": user.favourites.contains(key), "rating": user.ratings.get(key)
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
        let l = self.limit.unwrap_or(50);
        ensure!(
            (1..=100).contains(&l) && self.offset <= 1_000_000,
            "invalid window"
        );
        Ok((self.offset, l))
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
    fn commit(self, ud: &UserDataService, id: &GameId) -> Result<Value> {
        let (mut changed, mut allowed) = (false, false);
        ud.update_if(Some(id), |d| {
            if d.hidden.contains(&self.key) || d.removed.contains_key(&self.key) {
                return false;
            }
            allowed = true;
            if let Some(on) = self.favourite {
                changed = if on {
                    d.favourites.insert(self.key.clone())
                } else {
                    d.favourites.remove(&self.key)
                };
            }
            if let Some(s) = self.rating {
                changed |= if s == 0 {
                    d.ratings.remove(&self.key).is_some()
                } else {
                    d.ratings.insert(self.key.clone(), s) != Some(s)
                };
            }
            changed
        });
        ensure!(allowed, "unavailable game");
        Ok(json!({ "changed": changed }))
    }
}

#[cfg(test)]
mod tests;
