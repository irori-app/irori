//! The user's play journal: notes on each game, several a day, each at the
//! time of day it is about (a note about the whole day has none). A note may
//! be about one capture (a screenshot or clip) and link others taken that
//! day; a moment marked in game ("Mark this moment") is a note waiting for
//! words. Notes live in `UserData::journal` (`state/library.json`), travel
//! with backups and sync (one register per note, see `sync::merge`), and are
//! found by [`search`].
//!
//! Irori before several notes a day kept one note per day under the
//! library file's `journal` key. The notes are written under
//! `journal_notes`, and that older key is still written beside them
//! ([`mirror`]: each day's notes joined in time order), so an older Irori
//! still shows every note's text and, rewriting the file, keeps it. Reading
//! ([`read`]) takes `journal_notes` when there are any, else migrates the
//! older key into whole-day notes; a day an older Irori edited (its text no
//! longer what the mirror would be) is kept as a whole-day note beside the
//! notes, so nothing either version wrote is lost.

use std::collections::BTreeMap;

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

/// Notes of every game: `GameId::key()` → local calendar day → that day's
/// notes, in `order`.
pub type Journal = BTreeMap<String, BTreeMap<NaiveDate, Vec<JournalEntry>>>;

/// The journal as Irori kept it before several notes a day: one note per
/// game and day.
pub type LegacyJournal = BTreeMap<String, BTreeMap<NaiveDate, JournalEntry>>;

/// Most screenshots one note links to.
pub const MAX_LINKED_SCREENSHOTS: usize = 12;

/// Prefix of the ids notes from the one-note-a-day journal get, followed by
/// their day, so the same old note gets the same id on every computer.
const DAY_NOTE_ID: &str = "day-";

fn is_false(b: &bool) -> bool {
    !*b
}

/// One note on one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JournalEntry {
    /// Names the note among its game's notes, through edits and on every
    /// computer. Given when the note is first written.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The local time of day the note is about; `None` for a note about the
    /// whole day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<NaiveTime>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub text: String,
    /// Paths of the screenshots of that day the note shows, in the order the
    /// user picked them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    /// The one screenshot or clip the note is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<String>,
    /// Marked in game to be written later.
    #[serde(skip_serializing_if = "is_false")]
    pub marked: bool,
    /// RFC 3339 time the note was last written.
    pub updated: String,
}

impl JournalEntry {
    /// Whether the note holds nothing worth keeping. A marked moment is
    /// kept until it is deleted, words or not.
    pub fn is_empty(&self) -> bool {
        self.title.trim().is_empty()
            && self.text.trim().is_empty()
            && self.screenshots.is_empty()
            && self.capture.is_none()
            && !self.marked
    }

    /// A marked moment that has no words yet.
    pub fn is_waiting(&self) -> bool {
        self.marked && self.title.trim().is_empty() && self.text.trim().is_empty()
    }

    /// The note as it is kept: title and text trimmed, screenshots without
    /// duplicates (or the capture) and at most [`MAX_LINKED_SCREENSHOTS`],
    /// dated `now`.
    pub fn normalized(mut self, now: &str) -> Self {
        self.title = self.title.trim().to_string();
        self.text = self.text.trim().to_string();
        self.capture = self.capture.filter(|c| !c.is_empty());
        let mut seen = std::collections::HashSet::new();
        if let Some(capture) = &self.capture {
            seen.insert(capture.clone());
        }
        self.screenshots
            .retain(|p| !p.is_empty() && seen.insert(p.clone()));
        self.screenshots.truncate(MAX_LINKED_SCREENSHOTS);
        self.updated = now.to_string();
        self
    }

    /// Whether every word of `query` (folded, see [`crate::search::fold`])
    /// is in the note's title or text.
    pub fn matches(&self, folded_query: &str) -> bool {
        if folded_query.is_empty() {
            return true;
        }
        let haystack = crate::search::fold(&format!("{} {}", self.title, self.text));
        folded_query
            .split(' ')
            .filter(|w| !w.is_empty())
            .all(|w| haystack.contains(w))
    }

    /// Every picture the note shows: its capture, then the linked ones.
    pub fn pictures(&self) -> impl Iterator<Item = &String> {
        self.capture.iter().chain(&self.screenshots)
    }
}

/// Most characters a "Where I left off" note keeps.
pub const MAX_LEFT_OFF: usize = 280;

/// Where the user left off in a game: one short note, shown under its
/// status, replaced as they go.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftOff {
    pub text: String,
    /// RFC 3339 time it was written.
    pub updated: String,
}

impl LeftOff {
    /// `text` as it is kept, dated `now`: trimmed and cut to
    /// [`MAX_LEFT_OFF`] characters; `None` when nothing is left.
    pub fn new(text: &str, now: &str) -> Option<Self> {
        let text: String = text.trim().chars().take(MAX_LEFT_OFF).collect();
        let text = text.trim_end().to_string();
        (!text.is_empty()).then(|| Self {
            text,
            updated: now.to_string(),
        })
    }
}

/// A fresh id for a new note.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The order of a day's notes: the whole-day note first, then by time, then
/// by when they were written.
fn order(a: &JournalEntry, b: &JournalEntry) -> std::cmp::Ordering {
    a.time
        .cmp(&b.time)
        .then_with(|| a.updated.cmp(&b.updated))
        .then_with(|| a.id.cmp(&b.id))
}

/// Take a note out of every day of `days`; returns the day it was on.
fn take_out(days: &mut BTreeMap<NaiveDate, Vec<JournalEntry>>, id: &str) -> Option<NaiveDate> {
    let mut found = None;
    for (day, notes) in days.iter_mut() {
        let before = notes.len();
        notes.retain(|n| n.id != id);
        if notes.len() != before {
            found = Some(*day);
        }
    }
    days.retain(|_, notes| !notes.is_empty());
    found
}

/// Write `entry` among the notes of `key` on `day`, dated `now`: it
/// replaces the note with its id (on any day), and gets a new id when it
/// has none. A note with nothing in it is removed instead. Returns the
/// note's id.
pub fn put(
    journal: &mut Journal,
    key: &str,
    day: NaiveDate,
    entry: JournalEntry,
    now: &str,
) -> String {
    let mut entry = entry.normalized(now);
    if entry.id.is_empty() {
        entry.id = new_id();
    }
    let id = entry.id.clone();
    let days = journal.entry(key.to_string()).or_default();
    take_out(days, &id);
    if !entry.is_empty() {
        let notes = days.entry(day).or_default();
        notes.push(entry);
        irori_core::util::sort_by(notes, order);
    }
    if days.is_empty() {
        journal.remove(key);
    }
    id
}

/// Remove the note `id` of `key`; returns it with the day it was on.
pub fn remove(journal: &mut Journal, key: &str, id: &str) -> Option<(NaiveDate, JournalEntry)> {
    let days = journal.get_mut(key)?;
    let found = days
        .iter()
        .find_map(|(day, notes)| notes.iter().find(|n| n.id == id).map(|n| (*day, n.clone())));
    take_out(days, id);
    if days.is_empty() {
        journal.remove(key);
    }
    found
}

/// Bring one-note-a-day notes into `journal` as whole-day notes. A note
/// already there (by its id, from an earlier migration or another
/// computer) is kept.
pub(crate) fn migrate(journal: &mut Journal, legacy: LegacyJournal) {
    for (key, days) in legacy {
        for (day, mut entry) in days {
            if entry.is_empty() {
                continue;
            }
            entry.id = format!("{DAY_NOTE_ID}{day}");
            entry.time = None;
            let days = journal.entry(key.clone()).or_default();
            let known = days.values().flatten().any(|n| n.id == entry.id);
            if !known {
                let notes = days.entry(day).or_default();
                notes.push(entry);
                irori_core::util::sort_by(notes, order);
            }
        }
    }
}

/// Prefix of the ids of whole-day notes an older Irori wrote over a day's
/// mirror, followed by the day and a hash of the text.
const OLDER_NOTE_ID: &str = "older-";

/// The day's notes as an older Irori keeps one note a day: a lone note
/// about the whole day as it is, otherwise every note's time, title and
/// text in the day's order, paragraph by paragraph; the pictures of them
/// all (captures first) up to [`MAX_LINKED_SCREENSHOTS`]. `None` for a day
/// with nothing to show.
fn day_mirror(notes: &[JournalEntry]) -> Option<JournalEntry> {
    let mut pictures: Vec<String> = Vec::new();
    for note in notes {
        for p in note.pictures() {
            if !pictures.contains(p) {
                pictures.push(p.clone());
            }
        }
    }
    pictures.truncate(MAX_LINKED_SCREENSHOTS);
    let updated = notes.iter().map(|n| n.updated.as_str()).max().unwrap_or("");
    let (title, text) = match notes {
        [one] if one.time.is_none() => (one.title.trim().to_string(), one.text.trim().to_string()),
        _ => {
            let paragraphs: Vec<String> = notes
                .iter()
                .filter_map(|n| {
                    let head: Vec<String> = n
                        .time
                        .map(|t| t.format("%H:%M").to_string())
                        .into_iter()
                        .chain(Some(n.title.trim().to_string()).filter(|t| !t.is_empty()))
                        .collect();
                    let body = n.text.trim();
                    if n.title.trim().is_empty() && body.is_empty() {
                        return None;
                    }
                    let head = head.join(" ");
                    Some(match (head.is_empty(), body.is_empty()) {
                        (true, _) => body.to_string(),
                        (false, true) => head,
                        (false, false) => format!("{head}\n{body}"),
                    })
                })
                .collect();
            (String::new(), paragraphs.join("\n\n"))
        }
    };
    let entry = JournalEntry {
        title,
        text,
        screenshots: pictures,
        updated: updated.to_string(),
        ..Default::default()
    };
    (!entry.is_empty()).then_some(entry)
}

/// The journal as an older Irori reads it (see `day_mirror`).
pub fn mirror(journal: &Journal) -> LegacyJournal {
    journal
        .iter()
        .map(|(key, days)| {
            let days: BTreeMap<NaiveDate, JournalEntry> = days
                .iter()
                .filter_map(|(day, notes)| Some((*day, day_mirror(notes)?)))
                .collect();
            (key.clone(), days)
        })
        .filter(|(_, days)| !days.is_empty())
        .collect()
}

/// Whether two one-note-a-day notes say the same (their dates aside).
fn same_words(a: &JournalEntry, b: &JournalEntry) -> bool {
    a.title.trim() == b.title.trim()
        && a.text.trim() == b.text.trim()
        && a.screenshots == b.screenshots
}

/// A hash of a note's words that is the same on every computer and build
/// (FNV-1a), for the id of a note an older Irori wrote.
fn words_hash(note: &JournalEntry) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let parts = [note.title.as_str(), note.text.as_str()]
        .into_iter()
        .chain(note.screenshots.iter().map(String::as_str));
    for part in parts {
        for byte in part.bytes().chain([0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The journal read from a file (or backup) holding `notes` under
/// `journal_notes` and `legacy` under the older `journal` key. Without
/// notes, the older key is all there is (an older Irori rewrote the file):
/// its days become whole-day notes. With both, a day whose older note no
/// longer says what [`mirror`] writes was edited by an older Irori: its
/// text is kept as a whole-day note beside that day's notes.
pub fn read(mut notes: Journal, legacy: LegacyJournal) -> Journal {
    if notes.is_empty() {
        migrate(&mut notes, legacy);
        return notes;
    }
    let written = mirror(&notes);
    for (key, days) in legacy {
        for (day, mut entry) in days {
            let unchanged = written
                .get(&key)
                .and_then(|d| d.get(&day))
                .is_some_and(|w| same_words(w, &entry));
            if unchanged || entry.is_empty() {
                continue;
            }
            entry.id = format!("{OLDER_NOTE_ID}{day}-{:016x}", words_hash(&entry));
            entry.time = None;
            entry.capture = None;
            entry.marked = false;
            let days = notes.entry(key.clone()).or_default();
            if !days.values().flatten().any(|n| n.id == entry.id) {
                let list = days.entry(day).or_default();
                list.push(entry);
                irori_core::util::sort_by(list, order);
            }
        }
    }
    notes
}

/// Add a backup's notes: a note from the backup is taken when the current
/// one of its id is missing or was written earlier.
pub fn merge(journal: &mut Journal, backup: &Journal) {
    for (key, days) in backup {
        for (day, notes) in days {
            for entry in notes {
                if entry.is_empty() || entry.id.is_empty() {
                    continue;
                }
                let current = journal
                    .get(key)
                    .and_then(|days| days.values().flatten().find(|n| n.id == entry.id));
                let newer =
                    current.is_none_or(|c| crate::backup_paths::later(&entry.updated, &c.updated));
                if newer {
                    let days = journal.entry(key.clone()).or_default();
                    take_out(days, &entry.id);
                    let list = days.entry(*day).or_default();
                    list.push(entry.clone());
                    irori_core::util::sort_by(list, order);
                }
            }
        }
    }
    journal.retain(|_, days| !days.is_empty());
}

/// Move the notes of `from` to `to` (one game that got another library
/// entry); notes `to` already has (by id) stay as they are.
pub(crate) fn carry_over(journal: &mut Journal, from: &str, to: &str) {
    let Some(days) = journal.remove(from) else {
        return;
    };
    let mine = journal.entry(to.to_string()).or_default();
    for (day, notes) in days {
        for note in notes {
            if !mine.values().flatten().any(|n| n.id == note.id) {
                let list = mine.entry(day).or_default();
                list.push(note);
                irori_core::util::sort_by(list, order);
            }
        }
    }
}

/// A journal holding `notes` (game key, day, note), each day in its order.
pub fn from_notes(notes: impl IntoIterator<Item = (String, NaiveDate, JournalEntry)>) -> Journal {
    let mut journal = Journal::new();
    for (key, day, note) in notes {
        journal
            .entry(key)
            .or_default()
            .entry(day)
            .or_default()
            .push(note);
    }
    for notes in journal.values_mut().flat_map(|days| days.values_mut()) {
        irori_core::util::sort_by(notes, order);
    }
    journal
}

/// The day's whole-day note to link pictures in (a clip just saved), or a
/// new one.
pub fn day_note(notes: &[JournalEntry]) -> JournalEntry {
    notes
        .iter()
        .find(|n| n.time.is_none() && n.capture.is_none() && !n.marked)
        .cloned()
        .unwrap_or_default()
}

/// Every note, newest day first, then by game key, then in the day's order.
pub fn all(journal: &Journal) -> Vec<(&str, NaiveDate, &JournalEntry)> {
    let mut list: Vec<_> = journal
        .iter()
        .flat_map(|(key, days)| {
            days.iter()
                .flat_map(move |(d, notes)| notes.iter().map(move |n| (key.as_str(), *d, n)))
        })
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)).then(order(a.2, b.2)));
    list
}

/// The notes of one game whose words hold every word of `query` (accents
/// and case ignored), newest day first. An empty query finds them all.
pub fn search<'a>(
    days: &'a BTreeMap<NaiveDate, Vec<JournalEntry>>,
    query: &str,
) -> Vec<(NaiveDate, &'a JournalEntry)> {
    let folded = crate::search::fold(query);
    days.iter()
        .rev()
        .flat_map(|(d, notes)| notes.iter().map(move |n| (*d, n)))
        .filter(|(_, n)| n.matches(&folded))
        .collect()
}

/// The newest note of one game, with its day.
pub fn latest(days: &BTreeMap<NaiveDate, Vec<JournalEntry>>) -> Option<(NaiveDate, &JournalEntry)> {
    days.iter()
        .next_back()
        .and_then(|(d, notes)| notes.last().map(|n| (*d, n)))
}

#[cfg(test)]
mod tests;
