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

/// Effective read/write scopes resolved from `ExtensionPermissions` by the caller.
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
}

/// Result of a blocking extension library operation; async achievement storage
/// and live notifications are finalized by `crates/services`.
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

/// Request context for [`execute_scoped`].
pub(crate) struct ScopedRequest<'a> {
    pub source: &'a str,
    pub scopes: &'a ExtensionScopes,
    pub method: &'a str,
    pub params: Value,
    pub hash: fn(&[u8]) -> String,
    pub running: &'a dyn Fn(&GameId) -> bool,
    pub selected_keys: &'a [String],
}

/// Legacy v1 entry point preserving existing test call signatures.
pub fn execute(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    source: &str,
    method: &str,
    params: Value,
    hash: fn(&[u8]) -> String,
    running: impl FnOnce(&GameId) -> bool,
) -> Result<Operation> {
    let running_fn = std::cell::RefCell::new(Some(running));
    let scopes = ExtensionScopes::legacy_default();
    let check = |id: &GameId| {
        if let Some(f) = running_fn.borrow_mut().take() {
            f(id)
        } else {
            false
        }
    };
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

/// Scoped entry point covering all v1 and extended library, structure, session,
/// undo, and achievement operations.
pub(crate) fn execute_scoped(
    userdata: &UserDataService,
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
    let user = userdata.snapshot();
    match method {
        "host.library.list" => {
            let query_win: Window = serde_json::from_value(params)?;
            let (start, count) = query_win.bounds()?;
            let mut total = 0;
            let mut items = Vec::new();
            for game in lib
                .games
                .iter()
                .filter(|g| query::visible_with_scopes(g, &user, scopes, lib.hidden_locked))
            {
                if total >= start && items.len() < count {
                    items.push(project(game, &user));
                }
                total += 1;
            }
            return Ok(Operation::Reply(json!({"items":items,"total":total})));
        }
        "host.library.query" => {
            ensure!(scopes.read_games, "missing library.read.games");
            return Ok(Operation::Reply(query::query(lib, &user, scopes, params)?));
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
            return Ok(Operation::Reply(json!({ "keys": keys })));
        }
        "host.library.stats_period" => {
            return Ok(Operation::Reply(query::stats_period(
                lib, &user, scopes, params,
            )?));
        }
        "host.library.apply_batch" => {
            return Ok(Operation::Reply(batch_undo::apply_batch(
                userdata, lib, source, scopes, params,
            )?));
        }
        "host.library.undo" => {
            return Ok(Operation::Reply(batch_undo::undo(
                userdata, source, params,
            )?));
        }
        "host.library.undo_list" => {
            let entries = batch_undo::ExtensionUndoLedger::list(source)?;
            return Ok(Operation::Reply(json!({ "entries": entries })));
        }
        "host.categories.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::create_category(
                userdata, source, params,
            )?));
        }
        "host.categories.rename" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::rename_category(
                userdata, source, params,
            )?));
        }
        "host.categories.delete" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::delete_category(
                userdata, source, params,
            )?));
        }
        "host.smart_categories.list" => {
            return Ok(Operation::Reply(structure::list_smart_categories(userdata)));
        }
        "host.smart_categories.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::create_smart_category(
                userdata, source, params,
            )?));
        }
        "host.smart_categories.delete" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::delete_smart_category(
                userdata, source, params,
            )?));
        }
        "host.statuses.list" => {
            return Ok(Operation::Reply(structure::list_statuses()?));
        }
        "host.statuses.create" => {
            ensure!(scopes.write_structure, "missing library.write.structure");
            return Ok(Operation::Reply(structure::create_status(source, params)?));
        }
        "host.sessions.add_batch" => {
            ensure!(scopes.write_playtime, "missing library.write.playtime");
            return Ok(Operation::Reply(structure::add_sessions_batch(
                userdata, lib, source, scopes, params, hash, running,
            )?));
        }
        "host.achievements.set_set" => {
            ensure!(
                scopes.write_achievements,
                "missing library.write.achievements"
            );
            return Ok(Operation::Reply(live_achievements::set_set(
                userdata, lib, source, scopes, params,
            )?));
        }
        "host.achievements.update_live" => {
            ensure!(scopes.write_unlocks, "missing library.write.unlocks");
            let o = live_achievements::update_live(userdata, lib, source, scopes, params)?;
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

    execute_per_game(
        userdata,
        lib,
        &user,
        ScopedRequest {
            source,
            scopes,
            method,
            params,
            hash,
            running,
            selected_keys,
        },
    )
}

fn execute_per_game(
    userdata: &UserDataService,
    lib: &LibrarySnapshot,
    user: &UserData,
    req: ScopedRequest<'_>,
) -> Result<Operation> {
    let ScopedRequest {
        source,
        scopes,
        method,
        params,
        hash,
        running,
        ..
    } = req;
    // Per-game methods require a valid visible `key`.
    let key = params["key"].as_str().context("game required")?;
    let (runner, app) = key.split_once(':').context("game required")?;
    let id = GameId::new(Runner::from_id(runner).context("invalid game")?, app);
    let game = lib
        .entry_of(&id)
        .filter(|g| {
            g.key_str().as_str() == key
                && query::visible_with_scopes(g, user, scopes, lib.hidden_locked)
        })
        .context("unavailable game")?;

    let value = match method {
        "host.library.get" => {
            ensure!(
                params.as_object().is_some_and(|args| args.len() == 1),
                "unexpected parameter"
            );
            if scopes.read_activity
                || scopes.read_art
                || scopes.read_notes
                || scopes.read_paths
                || scopes.read_hidden
            {
                query::project_scoped(game, user, scopes, lib.hidden_locked)
            } else {
                project(game, user)
            }
        }
        "host.library.update" => {
            let edit: Edit = serde_json::from_value(params)?;
            edit.check()?;
            edit.commit(userdata, &id)?
        }
        "host.collections.list" | "host.categories.list" => {
            collections::list(user, key, params.clone())?
        }
        "host.collections.update" | "host.categories.update" => {
            collections::update(userdata, &id, params)?
        }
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
        "host.achievements.get_set" => {
            let src = params
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_owned);
            return Ok(Operation::AchievementSet {
                key: id.key(),
                source: src,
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

impl ExtensionScopes {
    pub fn from_bits(read: u16, write: u16) -> Self {
        Self {
            read_games: read & (1 << 0) != 0,
            read_playtime: read & (1 << 1) != 0,
            read_activity: read & (1 << 2) != 0,
            read_art: read & (1 << 3) != 0,
            read_notes: read & (1 << 4) != 0,
            read_paths: read & (1 << 5) != 0,
            read_hidden: read & (1 << 6) != 0,
            write_status: write & (1 << 0) != 0,
            write_categories: write & (1 << 1) != 0,
            write_structure: write & (1 << 2) != 0,
            write_metadata: write & (1 << 3) != 0,
            write_favourite: write & (1 << 4) != 0,
            write_rating: write & (1 << 5) != 0,
            write_notes: write & (1 << 6) != 0,
            write_achievements: write & (1 << 7) != 0,
            write_unlocks: write & (1 << 8) != 0,
            write_playtime: write & (1 << 9) != 0,
            write_hidden: write & (1 << 10) != 0,
        }
    }
}

pub enum LaunchCommand {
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

pub fn parse_launch_command(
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
    let (runner_id, app) = key.split_once(':').context("invalid game key")?;
    let id = GameId::new(Runner::from_id(runner_id).context("invalid runner")?, app);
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

pub(crate) fn extract_batch_events(result: &Value) -> Option<BatchEvents> {
    if result["changed"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let strs = |k: &str| {
        result[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let status = result["status_changes"]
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

// Old local metadata can contain a path or a signed URL as a fallback label.
pub(super) fn safe_text(text: &str, limit: usize) -> String {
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
