//! Append-only imports and bounded history pages. Do not change remote
//! achievement totals, the current session, or the store account.
use super::*;
use irori_core::util::{parse_rfc3339, unix_now};
use irori_core_io::json_store;
use irori_file_achievements::index::{AchievementIndex, GameAchievements};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) fn sessions(id: &GameId, params: Value) -> Result<Value> {
    let (start, count) = serde_json::from_value::<Window>(params)?.bounds()?;
    let (total, rows) = crate::sessions::history_page(&id.key(), start, count)?;
    let items=rows.into_iter().map(|row|json!({
        "started":safe_text(&row.started,40),"seconds":row.seconds,"manual":row.manual,"crashed":row.crashed
    })).collect::<Vec<_>>();
    Ok(json!({"total":total,"items":items}))
}

pub(super) fn add(
    userdata: &UserDataService,
    source: &str,
    id: &GameId,
    params: Value,
    hash: fn(&[u8]) -> String,
) -> Result<Value> {
    let session = serde_json::from_value::<SessionInput>(params)?.prepare(source, hash)?;
    let added = crate::sessions::insert_import(&session)?;
    if added {
        userdata.update(Some(id), |data| apply_time(data, &session));
    }
    Ok(json!({"added":added}))
}

pub(super) fn import(id: GameId, source: &str, params: Value) -> Result<Operation> {
    let rows = serde_json::from_value::<Unlocks>(params)?.prepare(source)?;
    Ok(Operation::Import(id, rows))
}

pub fn history_page(snapshot: &AchievementIndex, key: &str, start: usize, count: usize) -> Value {
    let rows = snapshot
        .games
        .get(key)
        .map(|game| {
            if game.history.is_empty() {
                game.recent.as_slice()
            } else {
                game.history.as_slice()
            }
        })
        .unwrap_or_default();
    let items = rows
        .iter()
        .skip(start)
        .take(count)
        .map(|unlock| {
            json!({
                "id":safe_text(&unlock.id,256),
                "name":safe_text(&unlock.name,128),
                "at":safe_text(&unlock.at,40)
            })
        })
        .collect::<Vec<_>>();

    json!({"items":items,"total":rows.len()})
}

pub fn merge_history(
    path: &std::path::Path,
    cached: Option<Arc<AchievementIndex>>,
    key: String,
    rows: Vec<Unlock>,
) -> Result<(Arc<AchievementIndex>, usize)> {
    let mut index = match cached {
        Some(value) => value,
        None => Arc::new(json_store::read::<AchievementIndex>(path)?.unwrap_or_default()),
    };
    let game = Arc::make_mut(&mut index).games.entry(key).or_default();
    let before = if game.history.is_empty() {
        &game.recent
    } else {
        &game.history
    };
    let known: std::collections::BTreeSet<_> =
        before.iter().map(|u| u.id.to_ascii_lowercase()).collect();
    let history: Vec<_> = rows
        .into_iter()
        .filter(|u| !known.contains(&u.id.to_ascii_lowercase()))
        .collect();
    let added = history.len();
    if added > 0 {
        anyhow::ensure!(
            known.iter().filter(|id| id.starts_with("ext:")).count() + added <= 2048,
            "too many imported achievements"
        );
        if game.history.is_empty() {
            game.history.clone_from(&game.recent);
        }
        game.keep_history(&GameAchievements {
            history,
            ..Default::default()
        });
        json_store::write(path, &*index)?;
    }
    Ok((index, added))
}

fn valid_id(id: &str) -> bool {
    (1..=96).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn timestamp(s: &str) -> Result<i64> {
    ensure!(s.len() <= 40, "invalid date");
    let timestamp = parse_rfc3339(s).context("timestamp required")?;
    ensure!(
        timestamp >= 0 && timestamp <= unix_now() as i64,
        "out of range date"
    );
    Ok(timestamp)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionInput {
    key: String,
    id: String,
    started: String,
    seconds: u64,
}
impl SessionInput {
    fn prepare(self, source: &str, hash: fn(&[u8]) -> String) -> Result<crate::Session> {
        let stamp = timestamp(&self.started)?;
        ensure!(
            valid_id(&self.id) && (1..=86_400).contains(&self.seconds),
            "invalid session"
        );
        ensure!(
            (stamp as u64).saturating_add(self.seconds) <= unix_now(),
            "unfinished session"
        );
        let stable = hash(format!("{source}\0{}\0{}", self.key, self.id).as_bytes());
        Ok(crate::Session {
            game: self.key,
            manual_id: Some(format!("ext-{stable}")),
            started: self.started,
            seconds: self.seconds,
            manual: true,
            ..Default::default()
        })
    }
}

fn apply_time(user: &mut UserData, session: &crate::Session) {
    let key = &session.game;
    let adjust = user.playtime_adjust.get(key).copied().unwrap_or_default();
    let seconds = crate::userdata::adjusted(
        user.counted_seconds(key).saturating_add(session.seconds),
        adjust,
    );
    let record = user.playtime.entry(key.clone()).or_default();
    record.total_minutes = seconds / 60;
    record.extra_seconds = seconds % 60;
    let stamp = parse_rfc3339(&session.started);
    if record
        .first_played
        .as_deref()
        .and_then(parse_rfc3339)
        .is_none_or(|old| Some(old) > stamp)
    {
        record.first_played = Some(session.started.clone());
    }
    if record
        .last_played
        .as_deref()
        .and_then(parse_rfc3339)
        .is_none_or(|old| Some(old) < stamp)
    {
        record.last_played = Some(session.started.clone());
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unlocks {
    #[serde(rename = "key")]
    _key: String,
    unlocks: Vec<UnlockInput>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnlockInput {
    id: String,
    name: String,
    at: String,
}
impl Unlocks {
    fn prepare(self, source: &str) -> Result<Vec<Unlock>> {
        ensure!((1..=100).contains(&self.unlocks.len()), "invalid page");
        let mut used = BTreeSet::new();
        self.unlocks
            .into_iter()
            .map(|r| {
                ensure!(
                    valid_id(&r.id) && used.insert(r.id.to_ascii_lowercase()),
                    "duplicate or invalid id"
                );
                ensure!(
                    !r.name.trim().is_empty()
                        && r.name.chars().count() <= 128
                        && !r.name.chars().any(char::is_control),
                    "invalid unlock name"
                );
                timestamp(&r.at)?;
                Ok(Unlock {
                    id: format!("ext:{source}:{}", r.id),
                    name: r.name,
                    at: r.at,
                    ..Default::default()
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_and_future_records_do_not_reach_storage() {
        for bad in [
            "",
            "tomorrow",
            "1960-01-01T00:00:00Z",
            "9999-01-01T00:00:00Z",
        ] {
            assert!(timestamp(bad).is_err());
        }
        let first = json!({"id":"FIRST","name":"Opening","at":"2020-01-01T00:00:00Z"});
        let duplicate = json!({"id":"first","name":"Opening","at":"2020-01-02T00:00:00Z"});
        let bad_id = json!({"id":"../outside","name":"First","at":"2020-01-01T00:00:00Z"});
        for rows in [
            json!([]),
            json!([first, duplicate]),
            json!([first, bad_id]),
            json!(vec![first.clone(); 101]),
        ] {
            let list: Unlocks =
                serde_json::from_value(json!({"key":"steam:1","unlocks":rows})).unwrap();
            assert!(list.prepare("demo.provider").is_err());
        }
        for seconds in [0, 86401] {
            let raw = json!({"key":"steam:1","id":"game","started":"2020-01-01T00:00:00Z","seconds":seconds});
            let session: SessionInput = serde_json::from_value(raw).unwrap();
            assert!(session.prepare("demo.provider", |_| "hash".into()).is_err());
        }
    }

    #[test]
    fn persistence_preserves_broken_index_instead_of_resetting_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        std::fs::write(&path, "incomplete").unwrap();
        assert!(merge_history(&path, None, "steam:1".into(), vec![Unlock::default()]).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "incomplete");
    }
}
