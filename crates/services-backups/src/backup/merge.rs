//! Merging a restored backup's library data and playtime into what is
//! already here, so an older backup never erases newer progress.

use irori_services::UserData;
use irori_services::sessions::Session;

use super::{LibraryBackup, PlaytimeBackup};

/// Add a backup's library data: favourites, hidden and removed games and
/// category members are added to what is there; custom titles, art and ratings from
/// the backup replace the current ones of the same game. A play status is
/// taken when it was set later than the current one, and a goal only for a
/// year without one. A journal note is taken when it was written later than
/// the current one of its id. Smart categories and the looks of manual ones come
/// back where none of that id or name is left; ones edited since are kept.
pub(super) fn merge_library(d: &mut UserData, lib: &LibraryBackup) {
    d.favourites.extend(lib.favourites.iter().cloned());
    d.hidden.extend(lib.hidden.iter().cloned());
    for (key, removed) in &lib.removed {
        d.removed
            .entry(key.clone())
            .or_insert_with(|| removed.clone());
    }
    for (name, games) in &lib.categories {
        d.categories
            .entry(name.clone())
            .or_default()
            .extend(games.iter().cloned());
    }
    for (key, o) in &lib.overrides {
        if !o.is_empty() {
            d.overrides.insert(key.clone(), o.clone());
        }
    }
    for (key, record) in &lib.play_status {
        let newer = d
            .play_status
            .get(key)
            .is_none_or(|current| later(&record.since, &current.since));
        if newer {
            d.play_status.insert(key.clone(), record.clone());
        }
    }
    irori_services::play_status::merge_history(&mut d.status_history, &lib.status_history);
    for (year, goal) in &lib.backlog_goals {
        d.backlog_goals.entry(*year).or_insert(*goal);
    }
    for (key, stars) in &lib.ratings {
        if *stars > 0 {
            d.ratings.insert(
                key.clone(),
                (*stars).min(irori_services::userdata::MAX_RATING),
            );
        }
    }
    let notes = irori_services::journal::read(lib.journal.clone(), lib.legacy_journal.clone());
    irori_services::journal::merge(&mut d.journal, &notes);
    for (key, left) in &lib.left_off {
        let newer = d
            .left_off
            .get(key)
            .is_none_or(|current| later(&left.updated, &current.updated));
        if newer && !left.text.trim().is_empty() {
            d.left_off.insert(key.clone(), left.clone());
        }
    }
    for (id, smart) in &lib.smart_categories {
        d.smart_categories
            .entry(id.clone())
            .or_insert_with(|| smart.clone());
    }
    for (name, look) in &lib.category_looks {
        if d.categories.contains_key(name) {
            d.category_looks
                .entry(name.clone())
                .or_insert_with(|| look.clone());
        }
    }
    // A rule made since the backup stays as it is now.
    d.field_rules.merge_missing(&lib.field_rules);
}

/// Whether RFC 3339 time `a` is after `b`; unreadable times are never later.
fn later(a: &str, b: &str) -> bool {
    let parse = |t: &str| chrono::DateTime::parse_from_rfc3339(t).ok();
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Keep, per game, the larger counted time and the widest first/last
/// played span. The user's own edit of a game's time stays as it is here,
/// else the backup's comes back; it is applied to the counted time, so it
/// never counts twice.
pub(super) fn merge_playtime(
    user: &mut irori_services::userdata::UserData,
    backup: &PlaytimeBackup,
) {
    use irori_services::userdata::{adjusted, record_seconds};
    for (key, b) in &backup.records {
        let backup_adjust = backup.adjust.get(key).copied().unwrap_or(0);
        let counted_backup = adjusted(record_seconds(b), -backup_adjust);
        let counted = user.counted_seconds(key).max(counted_backup);
        let adjust = *user
            .playtime_adjust
            .entry(key.clone())
            .or_insert(backup_adjust);
        if adjust == 0 {
            user.playtime_adjust.remove(key);
        }
        let c = user.playtime.entry(key.clone()).or_default();
        let seconds = adjusted(counted, adjust);
        irori_services::playtime_sync::merge_backup_playtime_record(c, b, seconds);
    }
}

/// Both histories without duplicates, oldest first.
pub(super) fn merge_sessions(mut current: Vec<Session>, backup: &[Session]) -> Vec<Session> {
    let to_add: Vec<usize> = {
        let mut seen: std::collections::HashSet<(&str, &str, Option<&str>)> = current
            .iter()
            .map(|s| (s.game.as_str(), s.started.as_str(), s.manual_id.as_deref()))
            .collect();
        backup
            .iter()
            .enumerate()
            .filter_map(|(ix, s)| {
                seen.insert((s.game.as_str(), s.started.as_str(), s.manual_id.as_deref()))
                    .then_some(ix)
            })
            .collect()
    };
    current.reserve(to_add.len());
    for ix in to_add {
        if let Some(s) = backup.get(ix) {
            current.push(s.clone());
        }
    }
    irori_core::util::sort_by(&mut current, |a, b| a.started.cmp(&b.started));
    current
}
