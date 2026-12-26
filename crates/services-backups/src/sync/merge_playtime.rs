//! Playtime and play-count CRDT merging for multi-device library sync.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::game::PlaytimeRecord;

use irori_services::sessions::Session;
use irori_services::userdata::{UserData, adjusted, record_seconds};

use super::{Lww, Millis, PlaytimeShare, Registers, Shared, parse_millis};

/// A session's identity across devices.
fn session_id(s: &Session) -> (&str, Millis, &str, Option<&str>) {
    // The same start written with another offset is the same session;
    // manual entries carry an explicit id so multiple entries in one day/month stay distinct.
    let at = parse_millis(&s.started).unwrap_or(Millis::MIN);
    let raw = if at == Millis::MIN {
        s.started.as_str()
    } else {
        ""
    };
    (s.game.as_str(), at, raw, s.manual_id.as_deref())
}

fn is_deleted_manual(s: &Session, deleted: &Lww<String, bool>) -> bool {
    s.manual
        && s.manual_id
            .as_deref()
            .is_some_and(|id| deleted.get(id).is_some_and(|r| r.value))
}

/// Every session of this device and the others (excluding tombstoned manual entries),
/// oldest first, and how many came from the others.
pub(super) fn union_sessions(
    local: &[Session],
    remotes: &[&Shared],
    deleted_manual: &Lww<String, bool>,
) -> (Vec<Session>, usize) {
    let mut seen: BTreeSet<(&str, Millis, &str, Option<&str>)> = BTreeSet::new();
    let mut all = Vec::with_capacity(local.len());
    for s in local {
        if !is_deleted_manual(s, deleted_manual) && seen.insert(session_id(s)) {
            all.push(s.clone());
        }
    }
    let mut added = 0;
    for remote in remotes {
        for s in &remote.sessions {
            if !is_deleted_manual(s, deleted_manual) && seen.insert(session_id(s)) {
                all.push(s.clone());
                added += 1;
            }
        }
    }
    irori_core::util::sort_by(&mut all, |a, b| {
        parse_millis(&a.started)
            .unwrap_or(0)
            .cmp(&parse_millis(&b.started).unwrap_or(0))
            .then_with(|| a.game.cmp(&b.game))
            .then_with(|| a.manual_id.cmp(&b.manual_id))
    });
    (all, added)
}

fn seconds_by_game(sessions: &[Session]) -> BTreeMap<&str, u64> {
    let mut out: BTreeMap<&str, u64> = BTreeMap::new();
    for s in sessions {
        *out.entry(s.game.as_str()).or_default() += s.seconds;
    }
    out
}

/// The merged playtime records, and the shares this device publishes.
/// Shares and totals count without the user's edits; `adjust`, the merged
/// edits, is applied to the merged totals.
pub(super) fn merge_playtime(
    local: &UserData,
    local_sessions: &[Session],
    all_sessions: &[Session],
    remotes: &[&Shared],
    regs: &Registers,
    adjust: &BTreeMap<String, i64>,
) -> (
    BTreeMap<String, PlaytimeRecord>,
    BTreeMap<String, PlaytimeShare>,
) {
    let mine = seconds_by_game(local_sessions);
    let all = seconds_by_game(all_sessions);
    let mut deleted_local: BTreeMap<&str, u64> = BTreeMap::new();
    for s in local_sessions {
        if is_deleted_manual(s, &regs.deleted_manual_sessions) {
            *deleted_local.entry(s.game.as_str()).or_default() += s.seconds;
        }
    }
    // The first and last session of each game; sessions are oldest first.
    let mut span: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for s in all_sessions {
        span.entry(s.game.as_str())
            .and_modify(|(_, last)| *last = s.started.as_str())
            .or_insert((s.started.as_str(), s.started.as_str()));
    }
    let mut shares: BTreeMap<String, PlaytimeShare> = BTreeMap::new();
    for (key, r) in &local.playtime {
        let covered = mine.get(key.as_str()).copied().unwrap_or(0);
        shares.insert(
            key.clone(),
            PlaytimeShare {
                floor_seconds: local.counted_seconds(key).saturating_sub(covered),
                first_played: r.first_played.clone(),
                last_played: r.last_played.clone(),
                play_count: r.play_count,
            },
        );
    }
    for remote in remotes {
        for (key, theirs) in &remote.playtime {
            let share = shares.entry(key.clone()).or_default();
            share.floor_seconds = share.floor_seconds.max(theirs.floor_seconds);
            share.first_played = earliest(share.first_played.take(), theirs.first_played.clone());
            share.last_played = latest(share.last_played.take(), theirs.last_played.clone());
            share.play_count = share.play_count.max(theirs.play_count);
        }
    }
    // A game played only through sessions another device sent, or whose
    // time was only ever set by hand.
    for key in all.keys() {
        shares.entry((*key).to_string()).or_default();
    }
    for key in adjust.keys() {
        shares.entry(key.clone()).or_default();
    }
    shares.retain(|key, _| !regs.playtime_removed.get(key).is_some_and(|r| r.value));

    let mut records = BTreeMap::new();
    for (key, share) in &shares {
        let local_record = local.playtime.get(key);
        let local_kept = local
            .counted_seconds(key)
            .saturating_sub(deleted_local.get(key.as_str()).copied().unwrap_or(0));
        let counted =
            (share.floor_seconds + all.get(key.as_str()).copied().unwrap_or(0)).max(local_kept);
        let seconds = adjusted(counted, adjust.get(key).copied().unwrap_or(0));
        let (first_session, last_session) = span
            .get(key.as_str())
            .map(|(f, l)| (Some(f.to_string()), Some(l.to_string())))
            .unwrap_or_default();
        let record = PlaytimeRecord {
            total_minutes: seconds / 60,
            extra_seconds: seconds % 60,
            first_played: earliest(share.first_played.clone(), first_session),
            last_played: latest(share.last_played.clone(), last_session),
            play_count: share.play_count,
        };
        // Keep the record as it was when merging didn't change it, so its
        // times keep the offset they were written with.
        let record = match local_record {
            Some(r) if same_record(r, &record) => r.clone(),
            _ => record,
        };
        records.insert(key.clone(), record);
    }
    (records, shares)
}

fn same_record(a: &PlaytimeRecord, b: &PlaytimeRecord) -> bool {
    let same_time = |x: &Option<String>, y: &Option<String>| match (x, y) {
        (Some(x), Some(y)) => parse_millis(x) == parse_millis(y),
        (x, y) => x == y,
    };
    record_seconds(a) == record_seconds(b)
        && same_time(&a.first_played, &b.first_played)
        && same_time(&a.last_played, &b.last_played)
        && a.play_count == b.play_count
}

fn earliest(a: Option<String>, b: Option<String>) -> Option<String> {
    pick_time(a, b, |x, y| x < y)
}

fn latest(a: Option<String>, b: Option<String>) -> Option<String> {
    pick_time(a, b, |x, y| x > y)
}

/// The one of two RFC 3339 times `better` prefers; a time that can't be
/// read loses to one that can.
fn pick_time(
    a: Option<String>,
    b: Option<String>,
    better: impl Fn(Millis, Millis) -> bool,
) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => match (parse_millis(&a), parse_millis(&b)) {
            (Some(x), Some(y)) if better(y, x) => Some(b),
            (None, Some(_)) => Some(b),
            _ => Some(a),
        },
        (a, b) => a.or(b),
    }
}
