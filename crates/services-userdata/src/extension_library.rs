//! Local projections and mutations for mediated extension calls.

use crate::{LibrarySnapshot, UserData, UserDataService};
use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{GameId, GameInfo};
use irori_file_achievements::index::Unlock;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub(crate) mod art_local;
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

pub(crate) const R_GAMES: u16 = 1;
pub(crate) const R_PLAYTIME: u16 = 2;
pub(crate) const R_ACTIVITY: u16 = 4;
pub(crate) const R_ART: u16 = 8;
pub(crate) const R_NOTES: u16 = 16;
pub(crate) const R_PATHS: u16 = 32;
pub(crate) const R_HIDDEN: u16 = 64;

pub(crate) const W_STATUS: u16 = 1;
pub(crate) const W_CATS: u16 = 2;
pub(crate) const W_STRUCT: u16 = 4;
pub(crate) const W_META: u16 = 8;
pub(crate) const W_FAV: u16 = 16;
pub(crate) const W_RATING: u16 = 32;
pub(crate) const W_NOTES: u16 = 64;
pub(crate) const W_ACH: u16 = 128;
pub(crate) const W_UNLOCKS: u16 = 256;
pub(crate) const W_PLAYTIME: u16 = 512;
pub(crate) const W_HIDDEN: u16 = 1024;
pub(crate) const W_ART: u16 = 2048;
pub(crate) const W_CREATE_LOCAL: u16 = 4096;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExtensionScopes {
    pub r: u16,
    pub w: u16,
}

impl ExtensionScopes {
    pub fn legacy_default() -> Self {
        Self {
            r: R_GAMES | R_PLAYTIME,
            w: 0,
        }
    }
    pub fn from_bits(r: u16, w: u16) -> Self {
        Self { r, w }
    }
    pub fn has_r(self, bit: u16) -> bool {
        self.r & bit != 0
    }
    pub fn has_w(self, bit: u16) -> bool {
        self.w & bit != 0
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
    AddLocal {
        title: String,
        path: std::path::PathBuf,
        label: String,
    },
    RemoveLocal {
        app_name: String,
        undo_id: String,
        label: String,
    },
}

pub fn record_local_add_undo(ext_id: &str, label: &str, app_name: &str) -> Result<String> {
    batch_undo::ExtensionUndoLedger::push(
        ext_id,
        label,
        batch_undo::UndoKind::LocalGameAdd {
            app_name: app_name.to_owned(),
        },
    )
}

pub(crate) struct ScopedRequest<'a> {
    pub source: &'a str,
    pub scopes: ExtensionScopes,
    pub method: &'a str,
    pub params: Value,
    pub hash: fn(&[u8]) -> String,
    pub running: &'a dyn Fn(&GameId) -> bool,
    pub selected_keys: &'a [String],
    pub files: Option<&'a irori_extensions::FileHandleStore>,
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
    let check = |id: &GameId| cell.borrow_mut().take().is_some_and(|f| f(id));
    execute_scoped(
        userdata,
        lib,
        ScopedRequest {
            source,
            scopes: ExtensionScopes::legacy_default(),
            method,
            params,
            hash,
            running: &check,
            selected_keys: &[],
            files: None,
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
        files,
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
            ensure!(scopes.has_r(R_GAMES), "missing library.read.games");
            return reply(query::query(lib, &user, scopes, params)?);
        }
        "host.library.selected" => {
            let keys: Vec<String> = selected_keys
                .iter()
                .filter(|k| query::resolve_visible_game(lib, &user, k, scopes).is_ok())
                .cloned()
                .collect();
            return reply(json!({ "keys": keys }));
        }
        "host.library.stats_period" => {
            return reply(query::stats_period(lib, &user, scopes, params)?);
        }
        "host.library.set_art" => {
            ensure!(scopes.has_w(W_ART), "missing library.write.art");
            return reply(art_local::set_art(
                ud, lib, source, scopes, files, params, hash,
            )?);
        }
        "host.library.add_local" => {
            ensure!(
                scopes.has_w(W_CREATE_LOCAL),
                "missing library.write.create_local"
            );
            let (title, path, label) = art_local::prepare_add_local(source, files, params)?;
            return Ok(Operation::AddLocal { title, path, label });
        }
        "host.library.find_by_path" => {
            return reply(art_local::find_by_path(
                lib, &user, source, scopes, files, params,
            )?);
        }
        "host.library.apply_batch" => {
            return reply(batch_undo::apply_batch(ud, lib, source, scopes, params)?);
        }
        "host.library.undo" => return batch_undo::undo(ud, source, params),
        "host.library.undo_list" => {
            return reply(json!({ "entries": batch_undo::ExtensionUndoLedger::list(source)? }));
        }
        "host.categories.create"
        | "host.categories.rename"
        | "host.categories.delete"
        | "host.smart_categories.create"
        | "host.smart_categories.delete"
        | "host.statuses.create" => {
            ensure!(scopes.has_w(W_STRUCT), "missing library.write.structure");
            return reply(match method {
                "host.categories.create" => structure::create_category(ud, source, params)?,
                "host.categories.rename" => structure::rename_category(ud, source, params)?,
                "host.categories.delete" => structure::delete_category(ud, source, params)?,
                "host.smart_categories.create" => {
                    structure::create_smart_category(ud, source, params)?
                }
                "host.smart_categories.delete" => {
                    structure::delete_smart_category(ud, source, params)?
                }
                _ => structure::create_status(source, params)?,
            });
        }
        "host.smart_categories.list" => return reply(structure::list_smart_categories(ud)),
        "host.statuses.list" => return reply(structure::list_statuses()?),
        "host.sessions.add_batch" => {
            ensure!(scopes.has_w(W_PLAYTIME), "missing library.write.playtime");
            return reply(structure::add_sessions_batch(
                ud, lib, source, scopes, params, hash, running,
            )?);
        }
        "host.achievements.set_set" => {
            ensure!(scopes.has_w(W_ACH), "missing library.write.achievements");
            return reply(live_achievements::set_set(ud, lib, source, scopes, params)?);
        }
        "host.achievements.update_live" => {
            ensure!(scopes.has_w(W_UNLOCKS), "missing library.write.unlocks");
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
    execute_game_scoped(
        ud,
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
            files,
        },
    )
}

fn execute_game_scoped(
    ud: &UserDataService,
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
    let key = params["key"].as_str().context("game required")?;
    let (id, game) = query::resolve_visible_game(lib, user, key, scopes)?;
    let val = match method {
        "host.library.get" => {
            ensure!(
                params.as_object().is_some_and(|a| a.len() == 1),
                "unexpected parameter"
            );
            if scopes.r & (R_ACTIVITY | R_ART | R_NOTES | R_PATHS | R_HIDDEN) != 0 {
                query::project_scoped(game, user, scopes, lib.hidden_locked)
            } else {
                project(game, user)
            }
        }
        "host.library.update" => {
            let e: Edit = serde_json::from_value(params)?;
            e.check()?;
            e.commit(ud, &id)?
        }
        "host.collections.list" | "host.categories.list" => {
            collections::list(user, key, params.clone())?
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
            return Ok(Operation::AchievementSet {
                key: id.key(),
                source: params
                    .get("source")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            });
        }
        "host.achievements.import" => {
            ensure!(!running(&id), "game is running");
            return history::import(id, source, params);
        }
        _ => bail!("unsupported operation"),
    };
    Ok(Operation::Reply(val))
}

pub(super) fn strict_obj<'a>(v: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>> {
    let m = v.as_object().context("expected object")?;
    ensure!(
        m.keys().all(|k| allowed.contains(&k.as_str())),
        "unexpected parameter"
    );
    Ok(m)
}
pub(super) fn req_str<'a>(m: &'a Map<String, Value>, k: &str) -> Result<&'a str> {
    m.get(k)
        .and_then(Value::as_str)
        .with_context(|| format!("missing '{k}'"))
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
