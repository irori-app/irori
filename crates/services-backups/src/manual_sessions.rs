//! CRUD and playtime reconciliation for user-logged manual play sessions
//! stored in `state/sessions.jsonl` alongside tracked launch sessions.

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, bail};
use chrono::{Datelike as _, NaiveDate};
use irori_core::GameId;
use irori_services::sessions::{self, Session, SessionPrecision};
use irori_services::userdata::adjusted;

use crate::Svc;

const MIN_YEAR: i32 = 1970;
const MAX_YEAR: i32 = 2100;
const MAX_MANUAL_SECONDS: u64 = 1_000_000 * 3600;

static MANUAL_ID_SEQ: AtomicU64 = AtomicU64::new(1);

/// Calendar target and precision for a manually logged playtime entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualSessionDate {
    /// Specific calendar day (`YYYY-MM-DD`).
    Day(NaiveDate),
    /// Calendar month without a specific day (`YYYY-MM`, `month` in `1..=12`).
    Month { year: i32, month: u32 },
}

impl ManualSessionDate {
    /// Session precision corresponding to this date target.
    pub fn precision(self) -> SessionPrecision {
        match self {
            Self::Day(_) => SessionPrecision::Day,
            Self::Month { .. } => SessionPrecision::Month,
        }
    }

    /// Representative calendar date (`YYYY-MM-01` for month-scoped entries).
    pub fn representative_date(self) -> Option<NaiveDate> {
        match self {
            Self::Day(d) => Some(d),
            Self::Month { year, month } => NaiveDate::from_ymd_opt(year, month, 1),
        }
    }

    /// Encode as a canonical noon-UTC RFC 3339 timestamp after validating bounds.
    pub fn to_rfc3339(self) -> Result<String> {
        let Some(date) = self.representative_date() else {
            bail!("Invalid manual playtime date");
        };
        if !(MIN_YEAR..=MAX_YEAR).contains(&date.year()) {
            bail!("Manual playtime year must be between {MIN_YEAR} and {MAX_YEAR}");
        }
        Ok(format!(
            "{:04}-{:02}-{:02}T12:00:00Z",
            date.year(),
            date.month(),
            date.day()
        ))
    }

    /// Extract a [`ManualSessionDate`] from a persisted [`Session`].
    pub fn from_session(session: &Session) -> Option<Self> {
        let date = parse_calendar_date(&session.started)?;
        match session.precision {
            SessionPrecision::Month => Some(Self::Month {
                year: date.year(),
                month: date.month(),
            }),
            SessionPrecision::Day | SessionPrecision::Exact => Some(Self::Day(date)),
        }
    }
}

/// One user-logged manual playtime entry stored in `sessions.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSession {
    pub id: String,
    pub game: String,
    pub date: ManualSessionDate,
    pub seconds: u64,
    pub started: String,
}

fn parse_calendar_date(started: &str) -> Option<NaiveDate> {
    let prefix = started.get(..10)?;
    NaiveDate::parse_from_str(prefix, "%Y-%m-%d").ok()
}

fn effective_manual_id(session: &Session) -> String {
    session
        .manual_id
        .clone()
        .unwrap_or_else(|| format!("legacy:{}:{}", session.started, session.seconds))
}

fn new_manual_id() -> String {
    let millis = chrono::Utc::now().timestamp_millis().max(0);
    let seq = MANUAL_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("m-{millis:x}-{:x}-{seq:x}", std::process::id())
}

fn validate_duration(seconds: u64) -> Result<()> {
    if seconds == 0 {
        bail!("Manual playtime entry must be longer than 0 minutes");
    }
    if seconds > MAX_MANUAL_SECONDS {
        bail!("Manual playtime entry is too large");
    }
    Ok(())
}

fn sort_sessions(list: &mut [Session]) {
    irori_core::util::sort_by(list, |a, b| {
        crate::sync::merge::parse_millis(&a.started)
            .unwrap_or(0)
            .cmp(&crate::sync::merge::parse_millis(&b.started).unwrap_or(0))
            .then_with(|| a.started.cmp(&b.started))
            .then_with(|| a.game.cmp(&b.game))
            .then_with(|| a.manual_id.cmp(&b.manual_id))
    });
}

fn session_bounds(sessions: &[Session], key: &str) -> (Option<String>, Option<String>) {
    let mut first: Option<(i64, &str)> = None;
    let mut last: Option<(i64, &str)> = None;
    for s in sessions.iter().filter(|s| s.game == key && !s.crashed) {
        let Some(ms) = crate::sync::merge::parse_millis(&s.started) else {
            continue;
        };
        if first.is_none_or(|(f, _)| ms < f) {
            first = Some((ms, s.started.as_str()));
        }
        if last.is_none_or(|(l, _)| ms > l) {
            last = Some((ms, s.started.as_str()));
        }
    }
    (
        first.map(|(_, s)| s.to_string()),
        last.map(|(_, s)| s.to_string()),
    )
}

fn pick_earlier(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => match (
            crate::sync::merge::parse_millis(&a),
            crate::sync::merge::parse_millis(&b),
        ) {
            (Some(x), Some(y)) if y < x => Some(b),
            (None, Some(_)) => Some(b),
            _ => Some(a),
        },
        (a, b) => a.or(b),
    }
}

fn pick_later(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => match (
            crate::sync::merge::parse_millis(&a),
            crate::sync::merge::parse_millis(&b),
        ) {
            (Some(x), Some(y)) if y > x => Some(b),
            (None, Some(_)) => Some(b),
            _ => Some(a),
        },
        (a, b) => a.or(b),
    }
}

impl Svc {
    /// Every manual playtime entry recorded for `id`, newest first.
    pub fn list_manual_sessions(&self, id: &GameId) -> Vec<ManualSession> {
        let key = id.key();
        let mut entries: Vec<ManualSession> = sessions::read_all()
            .into_iter()
            .filter(|s| s.manual && !s.crashed && s.game == key)
            .filter_map(|s| {
                let date = ManualSessionDate::from_session(&s)?;
                let id = effective_manual_id(&s);
                Some(ManualSession {
                    id,
                    game: s.game,
                    date,
                    seconds: s.seconds,
                    started: s.started,
                })
            })
            .collect();
        irori_core::util::sort_by(&mut entries, |a, b| {
            crate::sync::merge::parse_millis(&b.started)
                .unwrap_or(0)
                .cmp(&crate::sync::merge::parse_millis(&a.started).unwrap_or(0))
                .then_with(|| b.id.cmp(&a.id))
        });
        entries
    }

    /// Log a new dated (`YYYY-MM-DD`) or monthly (`YYYY-MM`) manual playtime entry
    /// in `sessions.jsonl` and add its seconds to `UserData::playtime` atomically.
    pub fn add_manual_session(
        &self,
        id: &GameId,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession> {
        validate_duration(seconds)?;
        let started = date.to_rfc3339()?;
        let key = id.key();
        let manual_id = new_manual_id();
        let session = Session {
            game: key.clone(),
            started: started.clone(),
            seconds,
            crashed: false,
            exit_code: None,
            manual: true,
            precision: date.precision(),
            manual_id: Some(manual_id.clone()),
        };

        let _playtime = self.sync().playtime_guard();
        let mut list = sessions::read_all();
        list.push(session);
        sort_sessions(&mut list);
        sessions::replace_all(&list)?;
        let delta = i64::try_from(seconds).unwrap_or(i64::MAX);
        self.apply_manual_playtime_delta(id, delta, &list, None, Some(&started));

        Ok(ManualSession {
            id: manual_id,
            game: key,
            date,
            seconds,
            started,
        })
    }

    /// Edit an existing manual playtime entry by replacing it with a new id
    /// and tombstoning the old id so Library Sync propagates the edit cleanly.
    pub fn edit_manual_session(
        &self,
        id: &GameId,
        manual_id: &str,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession> {
        validate_duration(seconds)?;
        let started = date.to_rfc3339()?;
        let key = id.key();

        let _playtime = self.sync().playtime_guard();
        let mut list = sessions::read_all();
        let Some(ix) = list
            .iter()
            .position(|s| s.manual && s.game == key && effective_manual_id(s) == manual_id)
        else {
            bail!("Manual playtime entry not found");
        };
        let old = list.remove(ix);
        let next_id = new_manual_id();
        list.push(Session {
            game: key.clone(),
            started: started.clone(),
            seconds,
            crashed: false,
            exit_code: None,
            manual: true,
            precision: date.precision(),
            manual_id: Some(next_id.clone()),
        });
        sort_sessions(&mut list);
        sessions::replace_all(&list)?;
        if let Some(old_id) = old.manual_id.as_deref() {
            self.sync().record_deleted_manual_session(old_id);
        }
        let delta = i128::from(seconds) - i128::from(old.seconds);
        let delta = i64::try_from(delta.clamp(i128::from(i64::MIN), i128::from(i64::MAX)))
            .unwrap_or_default();
        self.apply_manual_playtime_delta(id, delta, &list, Some(&old.started), Some(&started));

        Ok(ManualSession {
            id: next_id,
            game: key,
            date,
            seconds,
            started,
        })
    }

    /// Remove an existing manual playtime entry, subtract its seconds from
    /// `UserData::playtime`, and record a sync tombstone so it does not resurrect.
    pub fn remove_manual_session(&self, id: &GameId, manual_id: &str) -> Result<bool> {
        let key = id.key();
        let _playtime = self.sync().playtime_guard();
        let mut list = sessions::read_all();
        let Some(ix) = list
            .iter()
            .position(|s| s.manual && s.game == key && effective_manual_id(s) == manual_id)
        else {
            return Ok(false);
        };
        let old = list.remove(ix);
        sessions::replace_all(&list)?;
        if let Some(old_id) = old.manual_id.as_deref() {
            self.sync().record_deleted_manual_session(old_id);
        }
        let delta = -i64::try_from(old.seconds).unwrap_or(i64::MAX);
        self.apply_manual_playtime_delta(id, delta, &list, Some(&old.started), None);
        Ok(true)
    }

    fn apply_manual_playtime_delta(
        &self,
        id: &GameId,
        delta_seconds: i64,
        sessions: &[Session],
        removed_started: Option<&str>,
        added_started: Option<&str>,
    ) {
        let key = id.key();
        let (first_remaining, last_remaining) = session_bounds(sessions, &key);
        self.userdata.update(Some(id), |d| {
            let old_counted = d.counted_seconds(&key);
            let new_counted = if delta_seconds >= 0 {
                old_counted.saturating_add(delta_seconds as u64)
            } else {
                old_counted.saturating_sub(delta_seconds.unsigned_abs())
            };
            let adjust = d.playtime_adjust.get(&key).copied().unwrap_or(0);
            let new_total = adjusted(new_counted, adjust);
            let rec = d.playtime.entry(key.clone()).or_default();
            rec.total_minutes = new_total / 60;
            rec.extra_seconds = new_total % 60;
            if let Some(removed) = removed_started {
                if rec.first_played.as_deref() == Some(removed) {
                    rec.first_played = first_remaining.clone();
                }
                if rec.last_played.as_deref() == Some(removed) {
                    rec.last_played = last_remaining.clone();
                }
            }
            if let Some(added) = added_started {
                rec.first_played = pick_earlier(rec.first_played.take(), Some(added.to_string()));
                rec.last_played = pick_later(rec.last_played.take(), Some(added.to_string()));
            }
            if rec.total_minutes == 0
                && rec.extra_seconds == 0
                && rec.first_played.is_none()
                && rec.last_played.is_none()
                && rec.play_count.is_none()
                && !d.playtime_adjust.contains_key(&key)
            {
                d.playtime.remove(&key);
            }
        });
    }
}

#[cfg(test)]
#[path = "manual_sessions_tests.rs"]
mod tests;
