//! Scoped library query, selection, and period statistics for extensions.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use irori_core::{GameId, GameInfo, util::parse_rfc3339};
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData};

use super::batch_undo::parse_game_id;
use super::{
    ExtensionScopes, R_ACTIVITY, R_ART, R_HIDDEN, R_NOTES, R_PATHS, R_PLAYTIME, safe_key,
    safe_text, strict_obj,
};

const MAX_QUERY_LIMIT: usize = 200;

pub(crate) fn visible_with_scopes(
    g: &GameInfo,
    user: &UserData,
    s: ExtensionScopes,
    hidden_locked: bool,
) -> bool {
    let key = g.key_str();
    !g.is_dlc
        && safe_key(&g.app_name)
        && !user.removed.contains_key(key.as_str())
        && (!user.hidden.contains(key.as_str()) || (s.has_r(R_HIDDEN) && !hidden_locked))
}

pub(crate) fn resolve_visible_game<'a>(
    lib: &'a LibrarySnapshot,
    user: &UserData,
    key: &str,
    s: ExtensionScopes,
) -> Result<(GameId, &'a GameInfo)> {
    let id = parse_game_id(key)?;
    let game = lib
        .entry_of(&id)
        .filter(|g| {
            g.key_str().as_str() == key && visible_with_scopes(g, user, s, lib.hidden_locked)
        })
        .context("unavailable game")?;
    Ok((id, game))
}

pub(crate) fn project_scoped(
    g: &GameInfo,
    user: &UserData,
    s: ExtensionScopes,
    hidden_locked: bool,
) -> Value {
    let ks = g.key_str();
    let k = ks.as_str();
    let ov = user.overrides.get(k);
    let title = ov.and_then(|o| o.title.as_deref()).unwrap_or(&g.title);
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
    let mut obj = match json!({
        "key": k, "app_name": g.app_name, "runner": g.runner_ref().id(),
        "title": safe_text(title, 240), "installed": g.is_installed, "is_installed": g.is_installed,
        "favourite": user.favourites.contains(k), "rating": user.ratings.get(k),
        "status": status, "categories": cats, "genres": ov.and_then(|o| o.genres.as_ref()).unwrap_or(&g.genres),
        "developer": dev, "publisher": pub_,
    }) {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    if let Some(o) = ov {
        for (f, v, lim) in [
            ("sort_title", o.sort_title.as_deref(), 240),
            ("description", o.description.as_deref(), 4_000),
            ("release_date", o.release_date.as_deref(), 32),
            ("series", o.series.as_deref(), 160),
        ] {
            if let Some(txt) = v {
                obj.insert(f.into(), json!(safe_text(txt, lim)));
            }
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
    if s.has_r(R_HIDDEN) && !hidden_locked {
        obj.insert("hidden".into(), json!(user.hidden.contains(k)));
    }
    let pt = user.playtime.get(k);
    if s.has_r(R_PLAYTIME) {
        obj.insert(
            "playtime_mins".into(),
            json!(pt.map_or(0, |p| p.total_minutes)),
        );
        obj.insert("play_count".into(), json!(pt.and_then(|p| p.play_count)));
    }
    if s.has_r(R_ACTIVITY) {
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
    if s.has_r(R_ART) {
        obj.insert("art".into(), json!({
            "cover": ov.and_then(|o| o.art_cover.as_deref()).or(g.art_cover.as_deref()),
            "square": ov.and_then(|o| o.art_square.as_deref()).or(g.art_square.as_deref()),
            "wide": ov.and_then(|o| o.art_wide.as_deref()).or(g.art_wide.as_deref()),
            "background": ov.and_then(|o| o.art_background.as_deref()).or(g.art_background.as_deref()),
            "logo": ov.and_then(|o| o.art_logo.as_deref()).or(g.art_logo.as_deref()),
            "icon": ov.and_then(|o| o.art_icon.as_deref()).or(g.art_icon.as_deref()),
        }));
    }
    if s.has_r(R_NOTES) {
        let notes: Vec<Value> = user.journal.get(k).into_iter().flat_map(|d| d.iter()).flat_map(|(day, l)| {
            l.iter().map(move |e| json!({ "id": e.id, "date": day.to_string(), "title": safe_text(&e.title, 160), "text": safe_text(&e.text, 4_000), "updated": e.updated }))
        }).take(50).collect();
        obj.insert("notes_count".into(), json!(notes.len()));
        obj.insert(
            "left_off".into(),
            json!(user.left_off.get(k).map(|l| &l.text)),
        );
        obj.insert("notes".into(), Value::Array(notes));
    }
    if s.has_r(R_PATHS) {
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

pub(crate) fn query(
    lib: &LibrarySnapshot,
    user: &UserData,
    s: ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let m = strict_obj(
        &params,
        &[
            "status",
            "category",
            "smart_group",
            "runner",
            "store",
            "installed",
            "favourite",
            "hidden",
            "query",
            "sort",
            "desc",
            "offset",
            "limit",
        ],
    )?;
    let (os, ob) = (
        |k: &str| m.get(k).and_then(Value::as_str),
        |k: &str| m.get(k).and_then(Value::as_bool),
    );
    let (offset, limit) = (
        m.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize,
        m.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize,
    );
    ensure!(
        (1..=MAX_QUERY_LIMIT).contains(&limit) && offset <= 1_000_000,
        "invalid query window"
    );
    let rf = os("runner").or_else(|| os("store"));
    let needle = os("query")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty());
    let sc = os("smart_group").and_then(|id| user.smart_categories.get(id));

    let mut matched: Vec<&GameInfo> = lib
        .games
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|g| visible_with_scopes(g, user, s, lib.hidden_locked))
        .filter(|g| {
            let ks = g.key_str();
            let k = ks.as_str();
            ob("installed").is_none_or(|i| g.is_installed == i)
                && ob("favourite").is_none_or(|f| user.favourites.contains(k) == f)
                && ob("hidden").is_none_or(|h| {
                    if !s.has_r(R_HIDDEN) || lib.hidden_locked {
                        !h
                    } else {
                        user.hidden.contains(k) == h
                    }
                })
                && rf.is_none_or(|r| g.runner_ref().id().eq_ignore_ascii_case(r))
                && os("status").is_none_or(|st| {
                    user.play_status
                        .get(k)
                        .and_then(|r| serde_json::to_value(r.status).ok())
                        .and_then(|v| v.as_str().map(|a| a.eq_ignore_ascii_case(st)))
                        .unwrap_or(false)
                })
                && os("category")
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

    match os("sort").unwrap_or("title") {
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
    if ob("desc").unwrap_or(false) {
        matched.reverse();
    }
    let total = matched.len();
    let items: Vec<Value> = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|g| project_scoped(g, user, s, lib.hidden_locked))
        .collect();
    Ok(json!({ "total": total, "items": items }))
}

pub(crate) fn stats_period(
    lib: &LibrarySnapshot,
    user: &UserData,
    s: ExtensionScopes,
    params: Value,
) -> Result<Value> {
    let m = strict_obj(&params, &["from", "to", "days"])?;
    let from_ts = match (
        m.get("from").and_then(Value::as_str),
        m.get("days").and_then(Value::as_u64),
    ) {
        (Some(f), _) => parse_rfc3339(f).context("invalid 'from'")?,
        (None, Some(d)) => {
            ensure!((1..=3650).contains(&d), "days must be 1..=3650");
            (irori_core::util::unix_now() as i64).saturating_sub((d * 86_400) as i64)
        }
        (None, None) => 0,
    };
    let to_ts = m
        .get("to")
        .and_then(Value::as_str)
        .map(|t| parse_rfc3339(t).context("invalid 'to'"))
        .transpose()?
        .unwrap_or(i64::MAX);
    ensure!(from_ts <= to_ts, "'from' must be <= 'to'");
    let (mut total_seconds, mut session_count, mut by_game) =
        (0u64, 0usize, BTreeMap::<String, (u64, usize)>::new());
    for sess in crate::sessions::read_all() {
        let Some(ts) = parse_rfc3339(&sess.started) else {
            continue;
        };
        if ts < from_ts || ts > to_ts || resolve_visible_game(lib, user, &sess.game, s).is_err() {
            continue;
        }
        total_seconds = total_seconds.saturating_add(sess.seconds);
        session_count += 1;
        let e = by_game.entry(sess.game).or_insert((0, 0));
        (e.0, e.1) = (e.0.saturating_add(sess.seconds), e.1 + 1);
    }
    let mut ranked: Vec<Value> = by_game
        .into_iter()
        .map(|(k, (secs, c))| json!({ "key": k, "seconds": secs, "sessions": c }))
        .collect();
    ranked.sort_by_key(|v| std::cmp::Reverse(v["seconds"].as_u64()));
    ranked.truncate(200);
    Ok(
        json!({ "total_seconds": total_seconds, "session_count": session_count, "games_played": ranked.len(), "by_game": ranked }),
    )
}
