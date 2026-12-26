//! Declarative Big Picture shelf composition (`BpShelfSlot`).
//!
//! Allows packs and user shelf overrides to order native shelves, specific
//! smart categories, specific manual collections, specific `bigpicture_shelf`
//! extension shelves, and the `AllCollections` / `AllExtensionShelves`
//! wildcards without duplicating already-placed shelves.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner};
use irori_services::{CategoryIndex, CategoryRef, LibrarySnapshot, PlayStatus, UserData};
use serde::{Deserialize, Serialize};

use crate::model::{Row, RowKind, date_added, sort_key};
use crate::text::store_name;
use crate::theme::ShelfKind;

/// Games on the "Recently added" shelf, and on the others that rank games.
const RECENTLY_ADDED: usize = 24;
/// Days without play after which an installed game counts as forgotten.
const FORGOTTEN_DAYS: i64 = 90;

fn parse_key(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

fn played_on(record: Option<&irori_core::PlaytimeRecord>) -> Option<chrono::NaiveDate> {
    let at = record?.last_played.as_deref()?;
    chrono::DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

pub(crate) fn push_native_shelf(
    shelf: ShelfKind,
    visible: &[&Arc<GameInfo>],
    by_key: &HashMap<String, &Arc<GameInfo>>,
    user: &UserData,
    max_recent: usize,
    today: chrono::NaiveDate,
    rows: &mut Vec<Row>,
) {
    let pick = |keep: &dyn Fn(&GameInfo) -> bool| -> Vec<Arc<GameInfo>> {
        visible
            .iter()
            .filter(|g| keep(g))
            .map(|g| (*g).clone())
            .collect()
    };
    let mut push_row = |kind: RowKind, games: Vec<Arc<GameInfo>>| rows.push(Row { kind, games });
    match shelf {
        ShelfKind::ContinuePlaying => push_row(
            RowKind::ContinuePlaying,
            user.recent_keys()
                .iter()
                .filter(|k| parse_key(k).is_some())
                .filter_map(|k| by_key.get(k.as_str()).map(|g| (*g).clone()))
                .take(max_recent.max(1))
                .collect(),
        ),
        ShelfKind::Favourites => push_row(
            RowKind::Favourites,
            pick(&|g| user.favourites.contains(&g.id().key())),
        ),
        ShelfKind::Installed => push_row(RowKind::Installed, pick(&|g| g.is_installed)),
        ShelfKind::RecentlyAdded => {
            let mut games = pick(&|g| date_added(g, user).is_some_and(|d| !d.is_empty()));
            irori_core::util::sort_by(&mut games, |a, b| {
                date_added(b, user)
                    .cmp(&date_added(a, user))
                    .then_with(|| sort_key(a).cmp(&sort_key(b)))
            });
            games.truncate(RECENTLY_ADDED);
            push_row(RowKind::RecentlyAdded, games);
        }
        ShelfKind::PlanToPlay => push_row(
            RowKind::PlanToPlay,
            pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::PlanToPlay)),
        ),
        ShelfKind::Playing => push_row(
            RowKind::Playing,
            pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::Playing)),
        ),
        ShelfKind::MostPlayed => {
            let minutes = |g: &GameInfo| {
                user.playtime
                    .get(&g.id().key())
                    .map_or(0, |p| p.total_minutes)
            };
            let mut games = pick(&|g| minutes(g) > 0);
            irori_core::util::sort_by(&mut games, |a, b| {
                minutes(b)
                    .cmp(&minutes(a))
                    .then_with(|| sort_key(a).cmp(&sort_key(b)))
            });
            games.truncate(RECENTLY_ADDED);
            push_row(RowKind::MostPlayed, games);
        }
        ShelfKind::Forgotten => {
            let last = |g: &GameInfo| played_on(user.playtime.get(&g.id().key()));
            let cutoff = today - chrono::Duration::days(FORGOTTEN_DAYS);
            let mut games = pick(&|g| g.is_installed && last(g).is_none_or(|d| d < cutoff));
            irori_core::util::sort_by(&mut games, |a, b| {
                last(a)
                    .cmp(&last(b))
                    .then_with(|| sort_key(a).cmp(&sort_key(b)))
            });
            games.truncate(RECENTLY_ADDED);
            push_row(RowKind::Forgotten, games);
        }
        ShelfKind::PickOfTheDay => {
            let mut games = pick(&|g| {
                g.is_installed
                    && !matches!(
                        user.play_status(&g.id().key()),
                        Some(PlayStatus::Beaten | PlayStatus::Abandoned)
                    )
            });
            irori_core::util::sort_by_key(&mut games, |g| g.id().key());
            let day = u64::from(chrono::Datelike::num_days_from_ce(&today).unsigned_abs());
            let games = match games.len() {
                0 => Vec::new(),
                len => {
                    let ix = (day.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) % len as u64;
                    vec![games.swap_remove(ix as usize)]
                }
            };
            push_row(RowKind::PickOfTheDay, games);
        }
        ShelfKind::Stores => {
            let mut runners: Vec<Runner> = visible.iter().map(|g| g.id().runner).collect();
            irori_core::util::sort_by_key(&mut runners, |r| store_name(r.clone()));
            runners.dedup();
            for r in runners {
                push_row(RowKind::Store(r.clone()), pick(&|g| g.runner_ref() == &r));
            }
        }
        ShelfKind::Systems => {
            for system in irori_engines::systems::all() {
                let id = system.id.as_str();
                push_row(
                    RowKind::System(id),
                    pick(&|g| g.system.as_deref() == Some(id)),
                );
            }
        }
    }
}

/// Maximum entries resolved from one `bigpicture_shelf` extension slot
/// (matching `crates/extensions/src/ui_slot.rs::MAX_SHELF_ENTRIES`).
pub const MAX_EXTENSION_SHELF_ENTRIES: usize = 32;

/// One ordered game reference returned by a `bigpicture_shelf` extension slot.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExtensionShelfEntry {
    pub runner: String,
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
}

/// Validated declarative shelf contributed by an extension's `bigpicture_shelf`
/// UI slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionShelfData {
    pub extension_id: String,
    pub title: String,
    #[serde(default)]
    pub entries: Vec<ExtensionShelfEntry>,
}

/// Declarative shelf slot in a Big Picture pack or user shelf composition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BpShelfSlot {
    /// Built-in Big Picture shelf (`installed`, `continue_playing`, ...).
    Native(ShelfKind),
    /// Specific smart category by its stable id (`smart:<id>`).
    SmartCategory(String),
    /// Specific manual collection by its name (`collection:<name>` / `manual:<name>`).
    ManualCollection(String),
    /// Specific `bigpicture_shelf` extension shelf by extension id (`ext:<ext_id>`).
    ExtensionShelf(String),
    /// Wildcard expanding to every remaining user collection (smart + manual,
    /// in user order) not already placed explicitly.
    AllCollections,
    /// Wildcard expanding to every remaining extension shelf not already
    /// placed explicitly.
    AllExtensionShelves,
}

impl BpShelfSlot {
    /// Default Home shelf composition matching Irori's classic order plus
    /// extension shelves at the end.
    pub fn default_slots() -> Vec<Self> {
        vec![
            Self::Native(ShelfKind::Installed),
            Self::AllCollections,
            Self::AllExtensionShelves,
        ]
    }

    /// Parse a single slot spec string from `manifest.json` (`bigpicture.shelves`)
    /// or `UiPrefs::big_picture_shelves`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        match trimmed {
            "all_collections" | "collections:*" | "*" => return Some(Self::AllCollections),
            "all_extension_shelves" | "extensions:*" | "ext:*" => {
                return Some(Self::AllExtensionShelves);
            }
            _ => {}
        }
        if let Some((prefix, rest)) = trimmed.split_once(':') {
            let value = rest.trim();
            if value.is_empty() {
                return None;
            }
            return match prefix.trim().to_ascii_lowercase().as_str() {
                "native" => ShelfKind::from_id(value).map(Self::Native),
                "smart" | "smart_category" => Some(Self::SmartCategory(value.to_owned())),
                "manual" | "collection" | "manual_collection" => {
                    Some(Self::ManualCollection(value.to_owned()))
                }
                "ext" | "extension" | "extension_shelf" => {
                    Some(Self::ExtensionShelf(value.to_owned()))
                }
                _ => None,
            };
        }
        ShelfKind::from_id(trimmed).map(Self::Native)
    }

    /// Canonical string representation suitable for round-trip serialization in
    /// pack manifests and preferences.
    pub fn to_spec(&self) -> String {
        match self {
            Self::Native(kind) => kind.id().to_owned(),
            Self::SmartCategory(id) => format!("smart:{id}"),
            Self::ManualCollection(name) => format!("collection:{name}"),
            Self::ExtensionShelf(ext_id) => format!("ext:{ext_id}"),
            Self::AllCollections => "all_collections".to_owned(),
            Self::AllExtensionShelves => "all_extension_shelves".to_owned(),
        }
    }

    /// Parse a list of raw slot strings, dropping unrecognized or duplicate
    /// entries while preserving order.
    pub fn parse_list<'a>(specs: impl IntoIterator<Item = &'a str>) -> Vec<Self> {
        let mut out = Vec::new();
        for raw in specs {
            if let Some(slot) = Self::parse(raw)
                && !out.contains(&slot)
            {
                out.push(slot);
            }
        }
        out
    }
}

/// Build Home's shelf rows from a [`BpShelfSlot`] composition list as of today.
pub fn build_rows_from_slots(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    slots: &[BpShelfSlot],
    index: &CategoryIndex,
    extension_shelves: &[ExtensionShelfData],
) -> Vec<Row> {
    let today = chrono::Local::now().date_naive();
    build_rows_from_slots_on(
        library,
        user,
        max_recent,
        slots,
        index,
        extension_shelves,
        today,
    )
}

/// Deterministic variant of [`build_rows_from_slots`] pinned to `today`.
pub fn build_rows_from_slots_on(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    slots: &[BpShelfSlot],
    index: &CategoryIndex,
    extension_shelves: &[ExtensionShelfData],
    today: chrono::NaiveDate,
) -> Vec<Row> {
    let visible: Vec<&Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| !user.is_hidden_from_home(&g.id().key()))
        .collect();
    let by_key: HashMap<String, &Arc<GameInfo>> =
        visible.iter().map(|g| (g.id().key(), *g)).collect();

    let ext_by_id: HashMap<&str, &ExtensionShelfData> = extension_shelves
        .iter()
        .map(|s| (s.extension_id.as_str(), s))
        .collect();

    let mut rows: Vec<Row> = Vec::new();
    let mut emitted_native: HashSet<ShelfKind> = HashSet::new();
    let mut emitted_categories: HashSet<CategoryRef> = HashSet::new();
    let mut emitted_extensions: HashSet<String> = HashSet::new();

    for slot in slots {
        match slot {
            BpShelfSlot::Native(kind) => {
                if emitted_native.insert(*kind) {
                    push_native_shelf(*kind, &visible, &by_key, user, max_recent, today, &mut rows);
                }
            }
            BpShelfSlot::SmartCategory(id) => {
                let cat = CategoryRef::Smart(id.clone());
                if emitted_categories.insert(cat.clone())
                    && let Some(smart) = user.smart_categories.get(id)
                {
                    let mut games = irori_ui::categories::games_in(&cat, library, user, index);
                    games.retain(|g| !user.is_hidden_from_home(&g.id().key()));
                    rows.push(Row {
                        kind: RowKind::Category(cat, smart.name.clone().into()),
                        games,
                    });
                }
            }
            BpShelfSlot::ManualCollection(name) => {
                let cat = CategoryRef::Manual(name.clone());
                if emitted_categories.insert(cat.clone()) && user.categories.contains_key(name) {
                    let mut games = irori_ui::categories::games_in(&cat, library, user, index);
                    games.retain(|g| !user.is_hidden_from_home(&g.id().key()));
                    rows.push(Row {
                        kind: RowKind::Category(cat, name.clone().into()),
                        games,
                    });
                }
            }
            BpShelfSlot::ExtensionShelf(ext_id) => {
                if emitted_extensions.insert(ext_id.clone())
                    && let Some(ext) = ext_by_id.get(ext_id.as_str())
                {
                    push_extension_shelf(ext, &by_key, &mut rows);
                }
            }
            BpShelfSlot::AllCollections => {
                for (cat, name) in user.categories_in_order() {
                    if emitted_categories.insert(cat.clone()) {
                        let mut games = irori_ui::categories::games_in(&cat, library, user, index);
                        games.retain(|g| !user.is_hidden_from_home(&g.id().key()));
                        rows.push(Row {
                            kind: RowKind::Category(cat, name.into()),
                            games,
                        });
                    }
                }
            }
            BpShelfSlot::AllExtensionShelves => {
                for ext in extension_shelves {
                    if emitted_extensions.insert(ext.extension_id.clone()) {
                        push_extension_shelf(ext, &by_key, &mut rows);
                    }
                }
            }
        }
    }

    rows.retain(|r| !r.games.is_empty());
    if rows.is_empty() && !visible.is_empty() {
        rows.push(Row {
            kind: RowKind::All,
            games: visible.iter().map(|g| (*g).clone()).collect(),
        });
    }
    rows
}

fn push_extension_shelf(
    ext: &ExtensionShelfData,
    by_key: &HashMap<String, &Arc<GameInfo>>,
    rows: &mut Vec<Row>,
) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut games: Vec<Arc<GameInfo>> = Vec::new();
    for entry in ext.entries.iter().take(MAX_EXTENSION_SHELF_ENTRIES) {
        let Some(runner) = Runner::from_id(entry.runner.trim()) else {
            continue;
        };
        let app = entry.app_name.trim();
        if app.is_empty() {
            continue;
        }
        let key = GameId::new(runner, app).key();
        if seen.insert(key.clone())
            && let Some(game) = by_key.get(key.as_str())
        {
            games.push((*game).clone());
        }
    }
    let title = if ext.title.trim().is_empty() {
        ext.extension_id.clone()
    } else {
        ext.title.trim().to_owned()
    };
    rows.push(Row {
        kind: RowKind::ExtensionShelf {
            extension_id: ext.extension_id.clone().into(),
            title: title.into(),
        },
        games,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(runner: Runner, app: &str, installed: bool) -> Arc<GameInfo> {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: app.to_uppercase(),
                is_installed: installed,
                installable: true,
                ..Default::default()
            }
            .finalize(),
        )
    }

    #[test]
    fn parses_and_round_trips_all_slot_variants() {
        let specs = [
            "installed",
            "smart:s-ready",
            "collection:RPG",
            "ext:community.hltb",
            "all_collections",
            "all_extension_shelves",
        ];
        let parsed = BpShelfSlot::parse_list(specs);
        assert_eq!(
            parsed,
            vec![
                BpShelfSlot::Native(ShelfKind::Installed),
                BpShelfSlot::SmartCategory("s-ready".into()),
                BpShelfSlot::ManualCollection("RPG".into()),
                BpShelfSlot::ExtensionShelf("community.hltb".into()),
                BpShelfSlot::AllCollections,
                BpShelfSlot::AllExtensionShelves,
            ]
        );
        let back: Vec<String> = parsed.iter().map(BpShelfSlot::to_spec).collect();
        assert_eq!(back, specs);

        // Aliases and deduplication work cleanly.
        let aliases = BpShelfSlot::parse_list([
            "native:favourites",
            "favourites",
            "manual:Indie",
            "extension:community.deck",
            "collections:*",
            "ext:*",
            "bogus:123",
            "smart:",
            "",
        ]);
        assert_eq!(
            aliases,
            vec![
                BpShelfSlot::Native(ShelfKind::Favourites),
                BpShelfSlot::ManualCollection("Indie".into()),
                BpShelfSlot::ExtensionShelf("community.deck".into()),
                BpShelfSlot::AllCollections,
                BpShelfSlot::AllExtensionShelves,
            ]
        );
    }

    #[test]
    fn composes_native_smart_manual_extension_and_wildcards_without_duplicates() {
        let games = vec![
            game(Runner::Gog, "a", true),
            game(Runner::Gog, "b", false),
            game(Runner::Steam, "c", true),
            game(Runner::Steam, "hidden_one", true),
        ];
        let lib = LibrarySnapshot::new(
            1,
            irori_services::copies::Grouped {
                entries: games,
                ..Default::default()
            },
            HashMap::new(),
        );
        let mut user = UserData::default();
        user.hidden.insert("steam:hidden_one".into());
        user.categories
            .insert("Backlog".into(), ["gog:b".to_string()].into());
        user.categories
            .insert("FavoritesCoOp".into(), ["steam:c".to_string()].into());
        let ready = irori_services::SmartCategory::new(
            "Ready",
            irori_services::Match::All,
            vec![irori_services::Rule::Installed { installed: true }],
            vec![],
        );
        user.smart_categories.insert("s-ready".into(), ready);
        let index = CategoryIndex::build(
            Default::default(),
            &lib,
            &user,
            &irori_services::smart_categories::Inputs::default(),
            &chrono::Local,
        );

        let ext_shelves = vec![
            ExtensionShelfData {
                extension_id: "community.hltb".into(),
                title: "Short Games".into(),
                entries: vec![
                    ExtensionShelfEntry {
                        runner: "gog".into(),
                        app_name: "b".into(),
                        subtitle: Some("4h".into()),
                    },
                    // Hidden game must be excluded; duplicate must be deduped.
                    ExtensionShelfEntry {
                        runner: "steam".into(),
                        app_name: "hidden_one".into(),
                        subtitle: None,
                    },
                    ExtensionShelfEntry {
                        runner: "gog".into(),
                        app_name: "b".into(),
                        subtitle: None,
                    },
                ],
            },
            ExtensionShelfData {
                extension_id: "community.friends".into(),
                title: "Friends Playing".into(),
                entries: vec![ExtensionShelfEntry {
                    runner: "steam".into(),
                    app_name: "c".into(),
                    subtitle: None,
                }],
            },
        ];

        // Explicit ordering: ExtensionShelf first, then ManualCollection, then Native,
        // then SmartCategory, then AllCollections (only remaining ones), then AllExtensionShelves (only remaining ones).
        let slots = vec![
            BpShelfSlot::ExtensionShelf("community.hltb".into()),
            BpShelfSlot::ManualCollection("Backlog".into()),
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::SmartCategory("s-ready".into()),
            BpShelfSlot::AllCollections,
            BpShelfSlot::AllExtensionShelves,
        ];

        let rows = build_rows_from_slots_on(
            &lib,
            &user,
            8,
            &slots,
            &index,
            &ext_shelves,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap(),
        );
        let kinds: Vec<RowKind> = rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                RowKind::ExtensionShelf {
                    extension_id: "community.hltb".into(),
                    title: "Short Games".into(),
                },
                RowKind::Category(CategoryRef::Manual("Backlog".into()), "Backlog".into()),
                RowKind::Installed,
                RowKind::Category(CategoryRef::Smart("s-ready".into()), "Ready".into()),
                // Only the remaining unplaced collection appears under AllCollections.
                RowKind::Category(
                    CategoryRef::Manual("FavoritesCoOp".into()),
                    "FavoritesCoOp".into(),
                ),
                // Only the remaining unplaced extension shelf appears under AllExtensionShelves.
                RowKind::ExtensionShelf {
                    extension_id: "community.friends".into(),
                    title: "Friends Playing".into(),
                },
            ]
        );
        // Extension shelf deduped and filtered hidden game.
        assert_eq!(rows[0].games.len(), 1);
        assert_eq!(rows[0].games[0].app_name, "b");
        assert_eq!(rows[0].kind.title(), "Short Games");
        assert_eq!(rows[0].kind.id(), "ext-community.hltb");
    }
}
