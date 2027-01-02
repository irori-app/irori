//! Scoped library query, selection, and period statistics for extensions.
//! Respects hidden-game privacy and PIN lock (`LibrarySnapshot::hidden_locked`).

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use irori_core::{GameInfo, util::parse_rfc3339};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData};

use super::{ExtensionScopes, safe_key, safe_text};

const MAX_QUERY_LIMIT: usize = 200;

/// True when `game` may be returned to an extension with `scopes`.
pub(crate) fn visible_with_scopes(
    game: &GameInfo,
    user: &UserData,
    scopes: &ExtensionScopes,
    hidden_locked: bool,
) -> bool {
    let key = game.key_str();
    if game.is_dlc || !safe_key(&game.app_name) || user.removed.contains_key(key.as_str()) {
        return false;
    }
    if user.hidden.contains(key.as_str()) {
        return scopes.read_hidden && !hidden_locked;
    }
    true
}

/// Project a single game according to the caller's granted read scopes.
pub(crate) fn project_scoped(
    game: &GameInfo,
    user: &UserData,
    scopes: &ExtensionScopes,
    hidden_locked: bool,
) -> Value {
    let key_s = game.key_str();
    let key = key_s.as_str();
    let ov = user.overrides.get(key);
    let title = ov
        .and_then(|o| o.title.as_deref())
        .unwrap_or(game.title.as_str());
    let categories: Vec<&str> = user
        .categories
        .iter()
        .filter(|(_, members)| members.contains(key))
        .map(|(name, _)| name.as_str())
        .collect();
    let status = user
        .play_status
        .get(key)
        .map(|r| serde_json::to_value(r.status).unwrap_or(Value::Null))
        .unwrap_or(Value::Null);
    let developer = ov
        .and_then(|o| o.developer.as_deref())
        .or(game.developer.as_deref())
        .map(|s| safe_text(s, 160));
    let publisher = ov
        .and_then(|o| o.publisher.as_deref())
        .or(game.publisher.as_deref())
        .map(|s| safe_text(s, 160));
    let genres = ov.and_then(|o| o.genres.as_ref()).unwrap_or(&game.genres);

    let mut obj = serde_json::Map::new();
    obj.insert("key".into(), json!(key));
    obj.insert("app_name".into(), json!(game.app_name));
    obj.insert("runner".into(), json!(game.runner_ref().id()));
    obj.insert("title".into(), json!(safe_text(title, 240)));
    obj.insert("installed".into(), json!(game.is_installed));
    obj.insert("is_installed".into(), json!(game.is_installed));
    obj.insert("favourite".into(), json!(user.favourites.contains(key)));
    obj.insert("rating".into(), json!(user.ratings.get(key)));
    obj.insert("status".into(), status);
    obj.insert("categories".into(), json!(categories));
    obj.insert("genres".into(), json!(genres));
    obj.insert("developer".into(), json!(developer));
    obj.insert("publisher".into(), json!(publisher));
    if let Some(o) = ov {
        if let Some(v) = &o.sort_title {
            obj.insert("sort_title".into(), json!(safe_text(v, 240)));
        }
        if let Some(v) = &o.description {
            obj.insert("description".into(), json!(safe_text(v, 4_000)));
        }
        if let Some(v) = &o.release_date {
            obj.insert("release_date".into(), json!(safe_text(v, 32)));
        }
        if let Some(v) = &o.series {
            obj.insert("series".into(), json!(safe_text(v, 160)));
        }
        if let Some(v) = &o.themes {
            obj.insert("themes".into(), json!(v));
        }
        if let Some(v) = o.critic_score {
            obj.insert("critic_score".into(), json!(v));
        }
        if let Some(v) = &o.age_ratings {
            obj.insert("age_ratings".into(), json!(v));
        }
        if !o.links.is_empty() {
            obj.insert("links".into(), json!(o.links));
        }
    }
    if game.runner_ref() == &irori_core::Runner::Steam {
        obj.insert("steam_app_id".into(), json!(game.app_name));
    }
    if scopes.read_hidden && !hidden_locked {
        obj.insert("hidden".into(), json!(user.hidden.contains(key)));
    }
    if scopes.read_playtime {
        let pt = user.playtime.get(key);
        obj.insert(
            "playtime_mins".into(),
            json!(pt.map_or(0, |p| p.total_minutes)),
        );
        obj.insert("play_count".into(), json!(pt.and_then(|p| p.play_count)));
    }
    if scopes.read_activity {
        let pt = user.playtime.get(key);
        obj.insert(
            "first_played".into(),
            json!(pt.and_then(|p| p.first_played.as_deref())),
        );
        obj.insert(
            "last_played".into(),
            json!(pt.and_then(|p| p.last_played.as_deref())),
        );
        obj.insert("first_seen".into(), json!(user.first_seen.get(key)));
    }
    if scopes.read_art {
        obj.insert(
            "art".into(),
            json!({
                "cover": ov.and_then(|o| o.art_cover.as_deref()).or(game.art_cover.as_deref()),
                "square": ov.and_then(|o| o.art_square.as_deref()).or(game.art_square.as_deref()),
                "wide": ov.and_then(|o| o.art_wide.as_deref()).or(game.art_wide.as_deref()),
                "background": ov.and_then(|o| o.art_background.as_deref()).or(game.art_background.as_deref()),
                "logo": ov.and_then(|o| o.art_logo.as_deref()).or(game.art_logo.as_deref()),
                "icon": ov.and_then(|o| o.art_icon.as_deref()).or(game.art_icon.as_deref()),
            }),
        );
    }
    if scopes.read_notes {
        let notes: Vec<Value> = user
            .journal
            .get(key)
            .into_iter()
            .flat_map(|days| days.iter())
            .flat_map(|(day, list)| {
                list.iter().map(move |e| {
                    json!({
                        "id": e.id,
                        "date": day.to_string(),
                        "title": safe_text(&e.title, 160),
                        "text": safe_text(&e.text, 4_000),
                        "updated": e.updated,
                    })
                })
            })
            .take(50)
            .collect();
        obj.insert("notes_count".into(), json!(notes.len()));
        obj.insert(
            "left_off".into(),
            json!(user.left_off.get(key).map(|l| &l.text)),
        );
        obj.insert("notes".into(), Value::Array(notes));
    }
    if scopes.read_paths {
        let path = game
            .install
            .as_ref()
            .map(|i| i.install_path.as_str())
            .filter(|p| !p.is_empty());
        obj.insert("install_path".into(), json!(path));
    }
    Value::Object(obj)
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct QueryParams {
    status: Option<String>,
    category: Option<String>,
    smart_group: Option<String>,
    runner: Option<String>,
    store: Option<String>,
    installed: Option<bool>,
    favourite: Option<bool>,
    hidden: Option<bool>,
    query: Option<String>,
    sort: Option<String>,
    desc: bool,
    offset: usize,
    limit: Option<usize>,
}

pub(crate) fn query(
    lib: &LibrarySnapshot,
    user: &UserData,
    scopes: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let q: QueryParams = serde_json::from_value(params)?;
    let limit = q.limit.unwrap_or(50);
    ensure!(
        (1..=MAX_QUERY_LIMIT).contains(&limit) && q.offset <= 1_000_000,
        "invalid query window"
    );
    let runner_filter = q.runner.as_deref().or(q.store.as_deref());
    let text_needle = q.query.as_deref().map(|s| s.trim().to_lowercase());
    let smart_cat = q
        .smart_group
        .as_deref()
        .and_then(|id| user.smart_categories.get(id));

    let mut matched: Vec<&GameInfo> = lib
        .games
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|g| visible_with_scopes(g, user, scopes, lib.hidden_locked))
        .filter(|g| {
            let key = g.key_str();
            let k = key.as_str();
            if let Some(inst) = q.installed
                && g.is_installed != inst
            {
                return false;
            }
            if let Some(fav) = q.favourite
                && user.favourites.contains(k) != fav
            {
                return false;
            }
            if let Some(hid) = q.hidden {
                if !scopes.read_hidden || lib.hidden_locked {
                    if hid {
                        return false;
                    }
                } else if user.hidden.contains(k) != hid {
                    return false;
                }
            }
            if let Some(rf) = runner_filter
                && !g.runner_ref().id().eq_ignore_ascii_case(rf)
            {
                return false;
            }
            if let Some(st) = q.status.as_deref() {
                let actual = user
                    .play_status
                    .get(k)
                    .and_then(|r| serde_json::to_value(r.status).ok())
                    .and_then(|v| v.as_str().map(str::to_owned));
                if actual
                    .as_deref()
                    .is_none_or(|a| !a.eq_ignore_ascii_case(st))
                {
                    return false;
                }
            }
            if let Some(cat) = q.category.as_deref()
                && !user
                    .categories
                    .get(cat)
                    .is_some_and(|members| members.contains(k))
            {
                return false;
            }
            if let Some(sc) = smart_cat
                && !sc.included_games.contains(k)
                && (sc.excluded_games.contains(k) || sc.manual_only)
            {
                return false;
            }
            if let Some(needle) = text_needle.as_deref().filter(|s| !s.is_empty()) {
                let title = user
                    .overrides
                    .get(k)
                    .and_then(|o| o.title.as_deref())
                    .unwrap_or(g.title.as_str());
                if !title.to_lowercase().contains(needle) {
                    return false;
                }
            }
            true
        })
        .collect();

    match q.sort.as_deref().unwrap_or("title") {
        "playtime" => matched.sort_by_key(|g| {
            let k = g.key_str();
            user.playtime.get(k.as_str()).map_or(0, |p| p.total_minutes)
        }),
        "last_played" => matched.sort_by(|a, b| {
            let ka = a.key_str();
            let kb = b.key_str();
            let la = user
                .playtime
                .get(ka.as_str())
                .and_then(|p| p.last_played.as_deref());
            let lb = user
                .playtime
                .get(kb.as_str())
                .and_then(|p| p.last_played.as_deref());
            la.cmp(&lb)
        }),
        "rating" => matched.sort_by_key(|g| {
            let k = g.key_str();
            user.ratings.get(k.as_str()).copied().unwrap_or(0)
        }),
        _ => matched.sort_by_key(|a| a.title.to_lowercase()),
    }
    if q.desc {
        matched.reverse();
    }

    let total = matched.len();
    let items: Vec<Value> = matched
        .into_iter()
        .skip(q.offset)
        .take(limit)
        .map(|g| project_scoped(g, user, scopes, lib.hidden_locked))
        .collect();
    Ok(json!({ "total": total, "items": items }))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct StatsPeriodParams {
    from: Option<String>,
    to: Option<String>,
    days: Option<u64>,
}

pub(crate) fn stats_period(
    lib: &LibrarySnapshot,
    user: &UserData,
    scopes: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let input: StatsPeriodParams = serde_json::from_value(params)?;
    let now = irori_core::util::unix_now() as i64;
    let from_ts = if let Some(from) = &input.from {
        parse_rfc3339(from).context("invalid 'from' timestamp")?
    } else if let Some(days) = input.days {
        ensure!((1..=3650).contains(&days), "days must be 1..=3650");
        now.saturating_sub((days * 86_400) as i64)
    } else {
        0
    };
    let to_ts = if let Some(to) = &input.to {
        parse_rfc3339(to).context("invalid 'to' timestamp")?
    } else {
        i64::MAX
    };
    ensure!(from_ts <= to_ts, "'from' must be <= 'to'");

    let sessions = crate::sessions::read_all();
    let mut total_seconds = 0u64;
    let mut session_count = 0usize;
    let mut by_game: BTreeMap<String, (u64, usize)> = BTreeMap::new();

    for s in sessions {
        let Some(ts) = parse_rfc3339(&s.started) else {
            continue;
        };
        if ts < from_ts || ts > to_ts {
            continue;
        }
        let Some((runner, app)) = s.game.split_once(':') else {
            continue;
        };
        let Some(r) = irori_core::Runner::from_id(runner) else {
            continue;
        };
        let id = irori_core::GameId::new(r, app);
        let Some(game) = lib.entry_of(&id) else {
            continue;
        };
        if !visible_with_scopes(game, user, scopes, lib.hidden_locked) {
            continue;
        }
        total_seconds = total_seconds.saturating_add(s.seconds);
        session_count += 1;
        let entry = by_game.entry(s.game).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(s.seconds);
        entry.1 += 1;
    }

    let mut ranked: Vec<Value> = by_game
        .into_iter()
        .map(|(key, (seconds, sessions))| {
            json!({ "key": key, "seconds": seconds, "sessions": sessions })
        })
        .collect();
    ranked.sort_by(|a, b| b["seconds"].as_u64().cmp(&a["seconds"].as_u64()));
    ranked.truncate(200);

    Ok(json!({
        "total_seconds": total_seconds,
        "session_count": session_count,
        "games_played": ranked.len(),
        "by_game": ranked,
    }))
}
