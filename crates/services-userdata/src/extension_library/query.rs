//! Scoped library query, selection, and period statistics for extensions.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use irori_core::{GameInfo, util::parse_rfc3339};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData};

use super::{ExtensionScopes, safe_key, safe_text};

const MAX_QUERY_LIMIT: usize = 200;

pub(crate) fn visible_with_scopes(
    g: &GameInfo,
    user: &UserData,
    s: &ExtensionScopes,
    hidden_locked: bool,
) -> bool {
    let key = g.key_str();
    if g.is_dlc || !safe_key(&g.app_name) || user.removed.contains_key(key.as_str()) {
        return false;
    }
    !user.hidden.contains(key.as_str()) || (s.read_hidden && !hidden_locked)
}

pub(crate) fn project_scoped(
    g: &GameInfo,
    user: &UserData,
    s: &ExtensionScopes,
    hidden_locked: bool,
) -> Value {
    let ks = g.key_str();
    let k = ks.as_str();
    let ov = user.overrides.get(k);
    let title = ov
        .and_then(|o| o.title.as_deref())
        .unwrap_or(g.title.as_str());
    let cats: Vec<&str> = user
        .categories
        .iter()
        .filter(|(_, m)| m.contains(k))
        .map(|(n, _)| n.as_str())
        .collect();
    let status = user
        .play_status
        .get(k)
        .and_then(|r| serde_json::to_value(r.status).ok())
        .unwrap_or(Value::Null);
    let dev = ov
        .and_then(|o| o.developer.as_deref())
        .or(g.developer.as_deref())
        .map(|v| safe_text(v, 160));
    let pub_ = ov
        .and_then(|o| o.publisher.as_deref())
        .or(g.publisher.as_deref())
        .map(|v| safe_text(v, 160));
    let genres = ov.and_then(|o| o.genres.as_ref()).unwrap_or(&g.genres);

    let mut obj = serde_json::Map::new();
    for (name, val) in [
        ("key", json!(k)),
        ("app_name", json!(g.app_name)),
        ("runner", json!(g.runner_ref().id())),
        ("title", json!(safe_text(title, 240))),
        ("installed", json!(g.is_installed)),
        ("is_installed", json!(g.is_installed)),
        ("favourite", json!(user.favourites.contains(k))),
        ("rating", json!(user.ratings.get(k))),
        ("status", status),
        ("categories", json!(cats)),
        ("genres", json!(genres)),
        ("developer", json!(dev)),
        ("publisher", json!(pub_)),
    ] {
        obj.insert(name.into(), val);
    }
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
    if g.runner_ref() == &irori_core::Runner::Steam {
        obj.insert("steam_app_id".into(), json!(g.app_name));
    }
    if s.read_hidden && !hidden_locked {
        obj.insert("hidden".into(), json!(user.hidden.contains(k)));
    }
    if s.read_playtime {
        let pt = user.playtime.get(k);
        obj.insert(
            "playtime_mins".into(),
            json!(pt.map_or(0, |p| p.total_minutes)),
        );
        obj.insert("play_count".into(), json!(pt.and_then(|p| p.play_count)));
    }
    if s.read_activity {
        let pt = user.playtime.get(k);
        obj.insert(
            "first_played".into(),
            json!(pt.and_then(|p| p.first_played.as_deref())),
        );
        obj.insert(
            "last_played".into(),
            json!(pt.and_then(|p| p.last_played.as_deref())),
        );
        obj.insert("first_seen".into(), json!(user.first_seen.get(k)));
    }
    if s.read_art {
        obj.insert("art".into(), json!({
            "cover": ov.and_then(|o| o.art_cover.as_deref()).or(g.art_cover.as_deref()),
            "square": ov.and_then(|o| o.art_square.as_deref()).or(g.art_square.as_deref()),
            "wide": ov.and_then(|o| o.art_wide.as_deref()).or(g.art_wide.as_deref()),
            "background": ov.and_then(|o| o.art_background.as_deref()).or(g.art_background.as_deref()),
            "logo": ov.and_then(|o| o.art_logo.as_deref()).or(g.art_logo.as_deref()),
            "icon": ov.and_then(|o| o.art_icon.as_deref()).or(g.art_icon.as_deref()),
        }));
    }
    if s.read_notes {
        let notes: Vec<Value> = user
            .journal
            .get(k)
            .into_iter()
            .flat_map(|d| d.iter())
            .flat_map(|(day, l)| {
                l.iter().map(move |e| {
                    json!({
                        "id": e.id, "date": day.to_string(), "title": safe_text(&e.title, 160),
                        "text": safe_text(&e.text, 4_000), "updated": e.updated,
                    })
                })
            })
            .take(50)
            .collect();
        obj.insert("notes_count".into(), json!(notes.len()));
        obj.insert(
            "left_off".into(),
            json!(user.left_off.get(k).map(|l| &l.text)),
        );
        obj.insert("notes".into(), Value::Array(notes));
    }
    if s.read_paths {
        obj.insert(
            "install_path".into(),
            json!(
                g.install
                    .as_ref()
                    .map(|i| i.install_path.as_str())
                    .filter(|p| !p.is_empty())
            ),
        );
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
    s: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let q: QueryParams = serde_json::from_value(params)?;
    let limit = q.limit.unwrap_or(50);
    ensure!(
        (1..=MAX_QUERY_LIMIT).contains(&limit) && q.offset <= 1_000_000,
        "invalid query window"
    );
    let rf = q.runner.as_deref().or(q.store.as_deref());
    let needle = q
        .query
        .as_deref()
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty());
    let sc = q
        .smart_group
        .as_deref()
        .and_then(|id| user.smart_categories.get(id));

    let mut matched: Vec<&GameInfo> = lib
        .games
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|g| visible_with_scopes(g, user, s, lib.hidden_locked))
        .filter(|g| {
            let ks = g.key_str();
            let k = ks.as_str();
            q.installed.is_none_or(|i| g.is_installed == i)
                && q.favourite.is_none_or(|f| user.favourites.contains(k) == f)
                && q.hidden.is_none_or(|h| {
                    if !s.read_hidden || lib.hidden_locked {
                        !h
                    } else {
                        user.hidden.contains(k) == h
                    }
                })
                && rf.is_none_or(|r| g.runner_ref().id().eq_ignore_ascii_case(r))
                && q.status.as_deref().is_none_or(|st| {
                    user.play_status
                        .get(k)
                        .and_then(|r| serde_json::to_value(r.status).ok())
                        .and_then(|v| v.as_str().map(|a| a.eq_ignore_ascii_case(st)))
                        .unwrap_or(false)
                })
                && q.category
                    .as_deref()
                    .is_none_or(|c| user.categories.get(c).is_some_and(|m| m.contains(k)))
                && sc.is_none_or(|c| {
                    c.included_games.contains(k)
                        || (!c.excluded_games.contains(k) && !c.manual_only)
                })
                && needle.as_deref().is_none_or(|n| {
                    user.overrides
                        .get(k)
                        .and_then(|o| o.title.as_deref())
                        .unwrap_or(&g.title)
                        .to_lowercase()
                        .contains(n)
                })
        })
        .collect();

    match q.sort.as_deref().unwrap_or("title") {
        "playtime" => matched.sort_by_key(|g| {
            user.playtime
                .get(g.key_str().as_str())
                .map_or(0, |p| p.total_minutes)
        }),
        "last_played" => matched.sort_by(|a, b| {
            let lp = |g: &GameInfo| {
                user.playtime
                    .get(g.key_str().as_str())
                    .and_then(|p| p.last_played.as_deref())
            };
            lp(a).cmp(&lp(b))
        }),
        "rating" => {
            matched.sort_by_key(|g| user.ratings.get(g.key_str().as_str()).copied().unwrap_or(0))
        }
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
        .map(|g| project_scoped(g, user, s, lib.hidden_locked))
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
    s: &ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let i: StatsPeriodParams = serde_json::from_value(params)?;
    let now = irori_core::util::unix_now() as i64;
    let from_ts = match (&i.from, i.days) {
        (Some(f), _) => parse_rfc3339(f).context("invalid 'from'")?,
        (None, Some(d)) => {
            ensure!((1..=3650).contains(&d), "days must be 1..=3650");
            now.saturating_sub((d * 86_400) as i64)
        }
        (None, None) => 0,
    };
    let to_ts =
        i.to.as_deref()
            .map(|t| parse_rfc3339(t).context("invalid 'to'"))
            .transpose()?
            .unwrap_or(i64::MAX);
    ensure!(from_ts <= to_ts, "'from' must be <= 'to'");

    let (mut total_seconds, mut session_count, mut by_game): (
        u64,
        usize,
        BTreeMap<String, (u64, usize)>,
    ) = (0, 0, BTreeMap::new());
    for sess in crate::sessions::read_all() {
        let Some(ts) = parse_rfc3339(&sess.started) else {
            continue;
        };
        if ts < from_ts || ts > to_ts {
            continue;
        }
        let Some((r, app)) = sess.game.split_once(':') else {
            continue;
        };
        let Some(runner) = irori_core::Runner::from_id(r) else {
            continue;
        };
        let Some(game) = lib.entry_of(&irori_core::GameId::new(runner, app)) else {
            continue;
        };
        if !visible_with_scopes(game, user, s, lib.hidden_locked) {
            continue;
        }
        total_seconds = total_seconds.saturating_add(sess.seconds);
        session_count += 1;
        let e = by_game.entry(sess.game).or_insert((0, 0));
        e.0 = e.0.saturating_add(sess.seconds);
        e.1 += 1;
    }
    let mut ranked: Vec<Value> = by_game
        .into_iter()
        .map(|(k, (secs, c))| json!({ "key": k, "seconds": secs, "sessions": c }))
        .collect();
    ranked.sort_by(|a, b| b["seconds"].as_u64().cmp(&a["seconds"].as_u64()));
    ranked.truncate(200);
    Ok(
        json!({ "total_seconds": total_seconds, "session_count": session_count, "games_played": ranked.len(), "by_game": ranked }),
    )
}
