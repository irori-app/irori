//! How library data from several computers becomes one, without losing any.
//!
//! Every value the user sets (a favourite, a rating, a play status, a
//! category and its games, a smart category, a category's pin and colour, a
//! custom title, a yearly goal) is a register:
//! the value with when and on which computer it was last set. Each sync
//! first records what changed here since the last one, then keeps, per
//! register, the one set last. Clearing a value is a change like any other,
//! so a removal reaches the other computers instead of coming back.
//!
//! Changes are noted within a minute of being made, also while the other
//! computers are out of reach. Their times come from a hybrid clock: never
//! earlier than the newest time seen from any computer. A change made after
//! seeing another computer's change therefore wins even when this
//! computer's clock is behind. Only edits made on two computers before
//! either saw the other's are decided by the clocks alone; the computer
//! whose edit lost reports it as a conflict.
//!
//! Values set before sync was turned on count as older than any change
//! made with sync (time 0), except play statuses, which carry their date.
//!
//! A game's own links are a register of their own, apart from its custom
//! title and art, so editing one on a computer and the other elsewhere
//! keeps both.
//!
//! Where the user left off in a game is a register per game, dated by when
//! it was written.
//!
//! Every journal note is a register of its own, by its game and id, so notes
//! written on two computers on the same day are both kept; a note edited on
//! both keeps the later edit. Notes written before sync was turned on carry
//! the time they were written, like play statuses.
//!
//! A smart category is one register holding the whole category. It is read
//! the way it was written, with whatever this version doesn't know kept in
//! it ([`irori_services::smart_categories`]), and compared as read: a computer that
//! can't read part of a category keeps it as it came and never notes it as
//! changed (or gone), so it can't publish an older copy or a deletion.
//!
//! Play status changes (the history behind each status) are merged as a
//! set, like sessions: every change made anywhere is kept once.
//!
//! Playtime is never summed twice. Sessions are merged as a set (a session
//! is its game and start time). Each computer also publishes, per game, the
//! time it knows of beyond its sessions (store totals, imports): its total
//! minus its sessions. The merged total is the largest of those plus every
//! session, so time played anywhere counts once.
//!
//! The user's own edit of a game's playtime is a register of its own: the
//! seconds added or taken away. Shares and the merged total are counted
//! without it, and the merged edit is applied after, so a game whose time
//! was set to five hours shows five hours (plus what is played later) on
//! every computer instead of adding up.
//!
//! A computer set to send only playtime ([`Scope::PlaytimeOnly`]) reads and
//! publishes only the playtime part of every file.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::SyncArtworkMode;
use irori_core::game::{GameLink, GameOverrides};
use serde::{Deserialize, Serialize};

use super::art::SyncedArtSlots;

use irori_services::journal::{JournalEntry, LeftOff};
use irori_services::play_status::PlayStatusRecord;
use irori_services::sessions::Session;
use irori_services::smart_categories::{CategoryLook, SmartCategory};
use irori_services::userdata::{RemovedGame, UserData};
pub use irori_sync::crdt::{Lww, Millis, Reg, Seen};

#[path = "merge_packs.rs"]
mod packs;
#[path = "merge_playtime.rs"]
mod playtime;
#[path = "merge_view.rs"]
mod view;
pub use packs::{
    AppliedPackSlots, LocalPackSlots, MergedPackSlots, PACK_SLOT_KEYS, PackSlotKey,
    PendingPackDownload, SyncedPackSlots, is_excluded_sync_artifact, is_local_only_pack_id,
    is_syncable_pack_id, is_syncable_pack_slot_key, merge_pack_slots, record_pack_slots,
    resolve_applied_pack_slots,
};
use playtime::merge_playtime;
pub use view::shared_overrides;
use view::{View, adjust_view, differing, rules_from, rules_view, values};

/// Every register a device publishes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Registers {
    pub favourites: Lww<String, bool>,
    pub hidden: Lww<String, bool>,
    pub ratings: Lww<String, Option<u8>>,
    pub play_status: Lww<String, Option<PlayStatusRecord>>,
    /// Whether each category exists (it may be empty).
    pub categories: Lww<String, bool>,
    /// Category name → game key → member.
    pub category_games: BTreeMap<String, Lww<String, bool>>,
    /// Custom titles and art from the web (see [`shared_overrides`]).
    pub overrides: Lww<String, Option<GameOverrides>>,
    pub backlog_goals: Lww<i32, Option<u32>>,
    /// Games whose playtime was removed (a store said it was a DLC's).
    pub playtime_removed: Lww<String, bool>,
    /// Smart categories by id, each whole.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub smart_categories: Lww<String, Option<SmartCategory>>,
    /// Pins and colours of manual categories, by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub category_looks: Lww<String, Option<CategoryLook>>,
    /// Each game's own links, whole, by game key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub links: Lww<String, Option<Vec<GameLink>>>,
    /// Journal notes, by [`note_key`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub journal: Lww<String, Option<SharedNote>>,
    /// Where the user left off, by game key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_off: Lww<String, Option<LeftOff>>,
    /// The user's playtime edits: seconds added (or taken away), by game
    /// key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub playtime_adjust: Lww<String, Option<i64>>,
    /// The library's field rules, by `<field>:<value>`; the replacement,
    /// empty for "remove".
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub field_rules: Lww<String, Option<String>>,
    /// Games explicitly followed in News.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub news_followed: Lww<String, bool>,
    /// Games muted in the unified News feed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub news_muted: Lww<String, bool>,
    /// Store games removed from the library, with their title, by game key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: Lww<String, Option<RemovedGame>>,
    /// Synced local-file artwork overrides, by game key (`LinksAndFiles` only).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub art_files: Lww<String, Option<SyncedArtSlots>>,
    /// Portable per-game setting overrides: game key -> setting key -> value (`None` = reset).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_settings: BTreeMap<String, Lww<String, Option<serde_json::Value>>>,
    /// Additive v1 declarative pack-slot assignments (`primaryPack`, `desktopPack`,
    /// `bigpicturePack`, `iconPack`, `glyphPack`, `soundPack` -> Hub pack ID).
    /// Ignored under [`Scope::PlaytimeOnly`]; excludes `local.*` and extension artifacts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pack_slots: Lww<String, Option<String>>,
}

/// A journal note with the game and day it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedNote {
    pub game: String,
    pub day: chrono::NaiveDate,
    pub note: JournalEntry,
}

/// The register key of a game's note: note ids are unique per game only.
fn note_key(game: &str, id: &str) -> String {
    format!("{game}#{id}")
}

/// The game a [`note_key`] names.
fn note_game(key: &str) -> &str {
    key.rsplit_once('#').map_or(key, |(game, _)| game)
}

impl Registers {
    /// The newest time in any register.
    pub fn newest(&self) -> Millis {
        fn max<K, T>(regs: &Lww<K, T>) -> Millis {
            regs.values().map(|r| r.at).max().unwrap_or(0)
        }
        [
            max(&self.favourites),
            max(&self.hidden),
            max(&self.ratings),
            max(&self.play_status),
            max(&self.categories),
            self.category_games.values().map(max).max().unwrap_or(0),
            max(&self.overrides),
            max(&self.backlog_goals),
            max(&self.playtime_removed),
            max(&self.smart_categories),
            max(&self.category_looks),
            max(&self.links),
            max(&self.journal),
            max(&self.left_off),
            max(&self.playtime_adjust),
            max(&self.field_rules),
            max(&self.news_followed),
            max(&self.news_muted),
            max(&self.removed),
            max(&self.art_files),
            self.game_settings.values().map(max).max().unwrap_or(0),
            max(&self.pack_slots),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
    }
}

/// What a device knows of a game's playtime beyond its sessions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaytimeShare {
    /// Seconds not covered by any session (store totals, imports).
    pub floor_seconds: u64,
    pub first_played: Option<String>,
    pub last_played: Option<String>,
    /// Highest launch count reported by a store (such as PlayStation Network).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_count: Option<u32>,
}

/// What one device publishes: its registers, playtime and sessions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shared {
    pub registers: Registers,
    pub playtime: BTreeMap<String, PlaytimeShare>,
    pub sessions: Vec<Session>,
    /// Every real play status change, by game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub status_history: irori_services::StatusHistory,
}

/// What a computer exchanges with the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// Everything: the organisation (favourites, categories, statuses…),
    /// playtime and sessions.
    #[default]
    Everything,
    /// Only playtime and sessions (`iroriSync.playtimeOnly`), for a computer
    /// the user doesn't keep organised: what it sets is never sent, and what
    /// the others set never changes it. Playtime removals travel, being part
    /// of playtime.
    PlaytimeOnly,
}

impl Scope {
    /// The part of `shared` this computer takes from, or sends to, another.
    pub fn filter(self, shared: &Shared) -> Shared {
        match self {
            Scope::Everything => shared.clone(),
            Scope::PlaytimeOnly => Shared {
                registers: Registers {
                    playtime_removed: shared.registers.playtime_removed.clone(),
                    playtime_adjust: shared.registers.playtime_adjust.clone(),
                    ..Default::default()
                },
                playtime: shared.playtime.clone(),
                sessions: shared.sessions.clone(),
                status_history: Default::default(),
            },
        }
    }
}

/// Which value a conflict is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictField {
    Favourite,
    Hidden,
    Rating,
    PlayStatus,
    Category,
    CategoryGame,
    Custom,
    Goal,
    Playtime,
    /// A journal note.
    Journal,
    /// Portable per-game launch, catalog, or runtime settings.
    GameSetting,
}

/// A change made here that lost to one made on another computer at about
/// the same time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conflict {
    pub field: ConflictField,
    /// The game key, category name or year.
    pub subject: String,
    /// The category of a [`ConflictField::CategoryGame`] conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The device whose change was kept.
    pub kept_from: String,
    pub kept_at: Millis,
}

/// The result of one merge.
#[derive(Debug, Clone, Default)]
pub struct Merged {
    pub data: UserData,
    pub registers: Registers,
    pub playtime: BTreeMap<String, PlaytimeShare>,
    /// Every session, oldest first, without duplicates.
    pub sessions: Vec<Session>,
    /// Sessions that came from other devices.
    pub sessions_added: usize,
    /// Values changed here by other devices.
    pub changed: usize,
    pub conflicts: Vec<Conflict>,
    /// Newest time seen, for the clock.
    pub clock: Millis,
}

/// This device's side of a merge.
pub struct Local<'a> {
    pub device: &'a str,
    pub data: &'a UserData,
    pub sessions: &'a [Session],
    /// The registers as of the last sync, with the changes recorded since.
    pub registers: &'a Registers,
    /// Games with playtime after the last sync.
    pub known_playtime: &'a BTreeSet<String>,
    /// The wall clock now.
    pub now: Millis,
    /// The newest time this device has seen.
    pub clock: Millis,
    /// [`Local::clock`] at the end of the last sync; changes made here
    /// later haven't reached the other devices yet. `None` before the first
    /// sync.
    pub synced: Option<Millis>,
}

/// When a change recorded now is dated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dating {
    /// Values set before this device first synced: time 0, or the date
    /// they carry.
    BeforeSync,
    /// A change made now, after everything seen so far.
    At(Millis),
}

impl Dating {
    /// The dating for changes found now on a device that has `synced`
    /// before (or not) and has seen times up to `clock`.
    pub fn for_now(synced: Option<Millis>, now: Millis, clock: Millis) -> Self {
        match synced {
            None => Dating::BeforeSync,
            Some(_) => Dating::At(now.max(clock + 1)),
        }
    }

    fn at(self, carried: Option<&str>) -> Millis {
        match self {
            Dating::BeforeSync => carried.and_then(parse_millis).unwrap_or(0).max(0),
            Dating::At(t) => t,
        }
    }
}

/// Record, as set by `me`, every value of `data` that differs from its
/// register. Returns how many changed.
pub fn record(
    regs: &mut Registers,
    data: &UserData,
    known_playtime: &BTreeSet<String>,
    me: &str,
    dating: Dating,
) -> usize {
    record_with_artwork(
        regs,
        data,
        known_playtime,
        me,
        dating,
        SyncArtworkMode::LinksOnly,
    )
}

/// [`record`] respecting `artwork`: when `Off`, local artwork edits are not
/// written into `regs.overrides`.
pub fn record_with_artwork(
    regs: &mut Registers,
    data: &UserData,
    known_playtime: &BTreeSet<String>,
    me: &str,
    dating: Dating,
    artwork: SyncArtworkMode,
) -> usize {
    let view = View::of_with_artwork(data, artwork, Some(&regs.overrides));
    record_with_view(regs, data, &view, known_playtime, me, dating)
}

fn record_with_view(
    regs: &mut Registers,
    data: &UserData,
    view: &View,
    known_playtime: &BTreeSet<String>,
    me: &str,
    dating: Dating,
) -> usize {
    let plain = dating.at(None);
    let mut changed = 0;
    changed += note(&mut regs.favourites, &view.favourites, me, |_| plain);
    changed += note(&mut regs.hidden, &view.hidden, me, |_| plain);
    changed += note(&mut regs.ratings, &view.ratings, me, |_| plain);
    changed += note(
        &mut regs.play_status,
        &view.play_status,
        me,
        |v: &Option<PlayStatusRecord>| dating.at(v.as_ref().map(|r| r.since.as_str())),
    );
    changed += note(&mut regs.categories, &view.categories, me, |_| plain);
    let empty_members: BTreeMap<String, bool> = BTreeMap::new();
    let names: BTreeSet<String> = regs
        .category_games
        .keys()
        .chain(view.category_games.keys())
        .cloned()
        .collect();
    for name in names {
        let members = view.category_games.get(&name).unwrap_or(&empty_members);
        let regs = regs.category_games.entry(name).or_default();
        changed += note(regs, members, me, |_| plain);
    }
    changed += note(&mut regs.overrides, &view.overrides, me, |_| plain);
    changed += note(&mut regs.backlog_goals, &view.backlog_goals, me, |_| plain);
    changed += note(
        &mut regs.smart_categories,
        &view.smart_categories,
        me,
        |_| plain,
    );
    changed += note(&mut regs.category_looks, &view.category_looks, me, |_| {
        plain
    });
    changed += note(&mut regs.links, &view.links, me, |_| plain);
    changed += note(
        &mut regs.journal,
        &view.journal,
        me,
        |v: &Option<SharedNote>| dating.at(v.as_ref().map(|n| n.note.updated.as_str())),
    );
    changed += note(
        &mut regs.left_off,
        &view.left_off,
        me,
        |v: &Option<LeftOff>| dating.at(v.as_ref().map(|l| l.updated.as_str())),
    );
    changed += note(&mut regs.playtime_adjust, &adjust_view(data), me, |_| plain);
    changed += note(&mut regs.field_rules, &rules_view(data), me, |_| plain);
    changed += note(&mut regs.news_followed, &view.news_followed, me, |_| plain);
    changed += note(&mut regs.news_muted, &view.news_muted, me, |_| plain);
    changed += note(&mut regs.removed, &view.removed, me, |_| plain);
    // Playtime removed here since the last sync, or back after a removal.
    for key in known_playtime {
        let removed = regs.playtime_removed.get(key).is_some_and(|r| r.value);
        if !data.playtime.contains_key(key) && !removed {
            set(&mut regs.playtime_removed, key, true, plain, me);
            changed += 1;
        }
    }
    for key in data.playtime.keys() {
        if regs.playtime_removed.get(key).is_some_and(|r| r.value) {
            set(&mut regs.playtime_removed, key, false, plain, me);
            changed += 1;
        }
    }
    changed
}

/// Merge this device's data with what other devices published.
pub fn merge(local: Local<'_>, remotes: &[&Shared]) -> Merged {
    merge_with_artwork(local, remotes, SyncArtworkMode::LinksOnly, None)
}

/// [`merge`] respecting `artwork` and optional local-file art slots (`LinksAndFiles`).
pub fn merge_with_artwork(
    local: Local<'_>,
    remotes: &[&Shared],
    artwork: SyncArtworkMode,
    local_art_files: Option<&BTreeMap<String, Option<SyncedArtSlots>>>,
) -> Merged {
    let me = local.device;
    let dating = Dating::for_now(local.synced, local.now, local.clock);
    let mut regs = local.registers.clone();
    let before = View::of_with_artwork(local.data, artwork, Some(&regs.overrides));
    record_with_view(
        &mut regs,
        local.data,
        &before,
        local.known_playtime,
        me,
        dating,
    );
    if let Some(files) = local_art_files {
        note(&mut regs.art_files, files, me, |_| dating.at(None));
    }

    // Keep the newest of every register. A change of ours replaced by
    // another device's that never saw it is a conflict.
    let mut conflicts = Vec::new();
    let mut lost = |field, subject: String, category: Option<String>, ours: Seen, theirs: Seen| {
        if ours.by == me && theirs.by != me && theirs.over < ours.at {
            conflicts.push(Conflict {
                field,
                subject,
                category,
                kept_from: theirs.by.to_string(),
                kept_at: theirs.at,
            });
        }
    };
    macro_rules! take_all {
        ($field:ident, $kind:expr) => {
            for remote in remotes {
                take(
                    &mut regs.$field,
                    &remote.registers.$field,
                    |key, ours, theirs| {
                        lost($kind, key.to_string(), None, ours.seen(), theirs.seen())
                    },
                );
            }
        };
    }
    take_all!(favourites, ConflictField::Favourite);
    take_all!(hidden, ConflictField::Hidden);
    take_all!(ratings, ConflictField::Rating);
    take_all!(play_status, ConflictField::PlayStatus);
    take_all!(categories, ConflictField::Category);
    take_all!(overrides, ConflictField::Custom);
    take_all!(backlog_goals, ConflictField::Goal);
    take_all!(playtime_removed, ConflictField::Playtime);
    take_all!(category_looks, ConflictField::Category);
    take_all!(links, ConflictField::Custom);
    take_all!(left_off, ConflictField::Journal);
    take_all!(playtime_adjust, ConflictField::Playtime);
    take_all!(field_rules, ConflictField::Custom);
    take_all!(news_followed, ConflictField::Custom);
    take_all!(news_muted, ConflictField::Custom);
    take_all!(removed, ConflictField::Custom);
    if artwork == SyncArtworkMode::LinksAndFiles {
        take_all!(art_files, ConflictField::Custom);
    }
    for remote in remotes {
        take(
            &mut regs.smart_categories,
            &remote.registers.smart_categories,
            |id, ours, theirs| {
                // Named as the user knew it here.
                let name = ours
                    .value
                    .as_ref()
                    .or(theirs.value.as_ref())
                    .map(|c| c.name.clone());
                lost(
                    ConflictField::Category,
                    id.clone(),
                    name,
                    ours.seen(),
                    theirs.seen(),
                )
            },
        );
    }
    for remote in remotes {
        take(
            &mut regs.journal,
            &remote.registers.journal,
            |key, ours, theirs| {
                lost(
                    ConflictField::Journal,
                    note_game(key).to_string(),
                    None,
                    ours.seen(),
                    theirs.seen(),
                )
            },
        );
    }
    for remote in remotes {
        for (name, theirs) in &remote.registers.category_games {
            let ours = regs.category_games.entry(name.clone()).or_default();
            take(ours, theirs, |key, ours, theirs| {
                lost(
                    ConflictField::CategoryGame,
                    key.clone(),
                    Some(name.clone()),
                    ours.seen(),
                    theirs.seen(),
                )
            });
        }
    }
    for remote in remotes {
        packs::merge_remote_pack_registers(
            &mut regs.pack_slots,
            &remote.registers.pack_slots,
            me,
            &mut conflicts,
        );
    }

    // Sessions and playtime.
    let (sessions, sessions_added) = union_sessions(local.sessions, remotes);
    let adjust: BTreeMap<String, i64> = values(&regs.playtime_adjust)
        .into_iter()
        .filter_map(|(key, seconds)| Some((key, seconds.filter(|s| *s != 0)?)))
        .collect();
    let (playtime, shares) = merge_playtime(
        local.data,
        local.sessions,
        &sessions,
        remotes,
        &regs,
        &adjust,
    );

    // The merged values, applied to this device's data.
    let mut data = local.data.clone();
    let changed = View::from_registers(&regs).apply(&mut data, &before, artwork);
    let playtime_changed = differing(&playtime, &local.data.playtime);
    data.playtime = playtime;
    let history_added: usize = remotes
        .iter()
        .map(|r| {
            irori_services::play_status::merge_history(&mut data.status_history, &r.status_history)
        })
        .sum();
    data.playtime_adjust = adjust;
    let rules = rules_from(&regs.field_rules);
    let rules_changed = usize::from(rules != local.data.field_rules);
    data.field_rules = rules;

    // A value the data can't hold as merged (a category kept for a game
    // added to it after it was deleted, a rating out of range) is recorded
    // as changed here, so every device ends up with the same.
    let seen = remotes
        .iter()
        .map(|r| r.registers.newest())
        .chain([local.clock, regs.newest()])
        .max()
        .unwrap_or(0);
    let known = data.playtime.keys().cloned().collect();
    record_with_artwork(
        &mut regs,
        &data,
        &known,
        me,
        Dating::At(local.now.max(seen + 1)),
        artwork,
    );

    let clock = regs.newest().max(seen);
    Merged {
        data,
        registers: regs,
        playtime: shares,
        sessions,
        sessions_added,
        changed: changed + playtime_changed + history_added + rules_changed,
        conflicts,
        clock,
    }
}

/// Record, as set by `me`, every value that differs from its register.
/// Returns how many changed.
pub(super) fn note<K: Ord + Clone, T: Default + PartialEq + Clone>(
    regs: &mut Lww<K, T>,
    current: &BTreeMap<K, T>,
    me: &str,
    at: impl Fn(&T) -> Millis,
) -> usize {
    let absent = T::default();
    let mut changed = 0;
    for (key, now) in current {
        let was = regs.get(key).map_or(&absent, |r| &r.value);
        if now != was {
            let when = at(now);
            set(regs, key, now.clone(), when, me);
            changed += 1;
        }
    }
    let removed: Vec<K> = regs
        .iter()
        .filter(|(k, r)| !current.contains_key(*k) && r.value != absent)
        .map(|(k, _)| k.clone())
        .collect();
    for key in removed {
        let when = at(&absent);
        set(regs, &key, T::default(), when, me);
        changed += 1;
    }
    changed
}

fn set<K: Ord + Clone, T>(regs: &mut Lww<K, T>, key: &K, value: T, at: Millis, by: &str) {
    let over = regs
        .get(key)
        .map_or(0, |r| if r.by == by { r.over } else { r.at });
    regs.insert(
        key.clone(),
        Reg {
            value,
            at,
            by: by.to_string(),
            over,
        },
    );
}

/// Take every register of `theirs` set after ours; `replaced` hears of each
/// one that replaces a different value of ours.
pub(super) fn take<K: Ord + Clone, T: Clone + PartialEq>(
    ours: &mut Lww<K, T>,
    theirs: &Lww<K, T>,
    mut replaced: impl FnMut(&K, &Reg<T>, &Reg<T>),
) {
    for (key, reg) in theirs {
        match ours.get(key) {
            Some(mine) if !reg.after(mine) => {}
            Some(mine) => {
                if mine.value != reg.value {
                    replaced(key, mine, reg);
                }
                ours.insert(key.clone(), reg.clone());
            }
            None => {
                ours.insert(key.clone(), reg.clone());
            }
        }
    }
}

/// A session's identity across devices.
fn session_id(s: &Session) -> (&str, Millis, &str) {
    // The same start written with another offset is the same session.
    let at = parse_millis(&s.started).unwrap_or(Millis::MIN);
    let raw = if at == Millis::MIN {
        s.started.as_str()
    } else {
        ""
    };
    (s.game.as_str(), at, raw)
}

/// Every session of this device and the others, oldest first, and how many
/// came from the others.
fn union_sessions(local: &[Session], remotes: &[&Shared]) -> (Vec<Session>, usize) {
    let mut seen: BTreeSet<(&str, Millis, &str)> = BTreeSet::new();
    let mut all = Vec::with_capacity(local.len());
    for s in local {
        if seen.insert(session_id(s)) {
            all.push(s.clone());
        }
    }
    let mut added = 0;
    for remote in remotes {
        for s in &remote.sessions {
            if seen.insert(session_id(s)) {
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

/// An RFC 3339 time in milliseconds.
pub fn parse_millis(t: &str) -> Option<Millis> {
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .map(|d| d.timestamp_millis())
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
