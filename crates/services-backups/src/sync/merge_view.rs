//! Materialized snapshot view used by [`super::merge`] to diff and apply
//! [`UserData`] against CRDT [`Registers`] without redundant cloning.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::game::{GameLink, GameOverrides};
use irori_settings_schema::SyncArtworkMode;

use irori_services::journal::LeftOff;
use irori_services::play_status::PlayStatusRecord;
use irori_services::smart_categories::{CategoryLook, SmartCategory};
use irori_services::userdata::{MAX_RATING, RemovedGame, UserData};

use super::{Lww, Registers, SharedNote, note_key};

/// The values the user sets, as maps from key to non-default value.
#[derive(Debug, Default, PartialEq)]
pub(super) struct View {
    pub(super) favourites: BTreeMap<String, bool>,
    pub(super) hidden: BTreeMap<String, bool>,
    pub(super) ratings: BTreeMap<String, Option<u8>>,
    pub(super) play_status: BTreeMap<String, Option<PlayStatusRecord>>,
    pub(super) categories: BTreeMap<String, bool>,
    pub(super) category_games: BTreeMap<String, BTreeMap<String, bool>>,
    pub(super) overrides: BTreeMap<String, Option<GameOverrides>>,
    pub(super) backlog_goals: BTreeMap<i32, Option<u32>>,
    pub(super) smart_categories: BTreeMap<String, Option<SmartCategory>>,
    pub(super) category_looks: BTreeMap<String, Option<CategoryLook>>,
    pub(super) links: BTreeMap<String, Option<Vec<GameLink>>>,
    pub(super) journal: BTreeMap<String, Option<SharedNote>>,
    pub(super) left_off: BTreeMap<String, Option<LeftOff>>,
    pub(super) news_followed: BTreeMap<String, bool>,
    pub(super) news_muted: BTreeMap<String, bool>,
    pub(super) removed: BTreeMap<String, Option<RemovedGame>>,
}

fn on(keys: &BTreeSet<String>) -> BTreeMap<String, bool> {
    keys.iter().map(|k| (k.clone(), true)).collect()
}

pub(super) fn values<K: Ord + Clone, T: Clone + Default + PartialEq>(
    regs: &Lww<K, T>,
) -> BTreeMap<K, T> {
    regs.iter()
        .filter(|(_, r)| r.value != T::default())
        .map(|(k, r)| (k.clone(), r.value.clone()))
        .collect()
}

impl View {
    pub(super) fn of_with_artwork(
        d: &UserData,
        artwork: SyncArtworkMode,
        prev_overrides: Option<&Lww<String, Option<GameOverrides>>>,
    ) -> Self {
        let overrides = match artwork {
            SyncArtworkMode::Off => overrides_without_local_art(&d.overrides, prev_overrides),
            SyncArtworkMode::LinksOnly | SyncArtworkMode::LinksAndFiles => d
                .overrides
                .iter()
                .filter_map(|(k, o)| Some((k.clone(), Some(shared_overrides(o)?))))
                .collect(),
        };
        Self {
            favourites: on(&d.favourites),
            hidden: on(&d.hidden),
            ratings: d
                .ratings
                .iter()
                .filter(|(_, s)| **s > 0)
                .map(|(k, s)| (k.clone(), Some(*s)))
                .collect(),
            play_status: d
                .play_status
                .iter()
                .map(|(k, r)| (k.clone(), Some(r.clone())))
                .collect(),
            categories: d.categories.keys().map(|k| (k.clone(), true)).collect(),
            category_games: d
                .categories
                .iter()
                .map(|(name, games)| (name.clone(), on(games)))
                .collect(),
            overrides,
            backlog_goals: d
                .backlog_goals
                .iter()
                .filter(|(_, g)| **g > 0)
                .map(|(y, g)| (*y, Some(*g)))
                .collect(),
            smart_categories: d
                .smart_categories
                .iter()
                .map(|(id, c)| (id.clone(), Some(shared_smart_category(c))))
                .collect(),
            category_looks: d
                .category_looks
                .iter()
                .filter(|(name, _)| d.categories.contains_key(*name))
                .filter_map(|(name, look)| Some((name.clone(), Some(shared_category_look(look)?))))
                .collect(),
            links: d
                .overrides
                .iter()
                .filter(|(_, o)| !o.links.is_empty())
                .map(|(k, o)| (k.clone(), Some(o.links.clone())))
                .collect(),
            journal: d
                .journal
                .iter()
                .flat_map(|(game, days)| {
                    days.iter().flat_map(move |(day, notes)| {
                        notes.iter().map(move |n| {
                            let shared = SharedNote {
                                game: game.clone(),
                                day: *day,
                                note: n.clone(),
                            };
                            (note_key(game, &n.id), Some(shared))
                        })
                    })
                })
                .collect(),
            left_off: d
                .left_off
                .iter()
                .map(|(k, l)| (k.clone(), Some(l.clone())))
                .collect(),
            news_followed: on(&d.news_followed),
            news_muted: on(&d.news_muted),
            removed: d
                .removed
                .iter()
                .map(|(k, r)| (k.clone(), Some(r.clone())))
                .collect(),
        }
    }

    pub(super) fn from_registers(regs: &Registers) -> Self {
        // A category deleted on one device stays when a game was added to
        // it later on another: that game's place in it isn't lost.
        let mut categories = values(&regs.categories);
        for (name, members) in &regs.category_games {
            let deleted = regs.categories.get(name);
            let revived = members
                .values()
                .any(|m| m.value && deleted.is_none_or(|d| m.after(d)));
            if revived {
                categories.insert(name.clone(), true);
            }
        }
        let category_games = categories
            .keys()
            .map(|name| {
                let members = regs
                    .category_games
                    .get(name)
                    .map(values)
                    .unwrap_or_default();
                (name.clone(), members)
            })
            .collect();
        Self {
            favourites: values(&regs.favourites),
            hidden: values(&regs.hidden),
            ratings: values(&regs.ratings),
            play_status: values(&regs.play_status),
            categories,
            category_games,
            overrides: values(&regs.overrides),
            backlog_goals: values(&regs.backlog_goals),
            smart_categories: values(&regs.smart_categories),
            category_looks: values(&regs.category_looks),
            links: values(&regs.links),
            journal: values(&regs.journal),
            left_off: values(&regs.left_off),
            news_followed: values(&regs.news_followed),
            news_muted: values(&regs.news_muted),
            removed: values(&regs.removed),
        }
    }

    /// How many values differ from `other`'s.
    fn differences(&self, other: &View) -> usize {
        let members = |a: &BTreeMap<String, BTreeMap<String, bool>>,
                       b: &BTreeMap<String, BTreeMap<String, bool>>| {
            let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            let empty = BTreeMap::new();
            names
                .into_iter()
                .map(|n| differing(a.get(n).unwrap_or(&empty), b.get(n).unwrap_or(&empty)))
                .sum::<usize>()
        };
        differing(&self.favourites, &other.favourites)
            + differing(&self.hidden, &other.hidden)
            + differing(&self.ratings, &other.ratings)
            + differing(&self.play_status, &other.play_status)
            + differing(&self.categories, &other.categories)
            + members(&self.category_games, &other.category_games)
            + differing(&self.overrides, &other.overrides)
            + differing(&self.backlog_goals, &other.backlog_goals)
            + differing(&self.smart_categories, &other.smart_categories)
            + differing(&self.category_looks, &other.category_looks)
            + differing(&self.links, &other.links)
            + differing(&self.journal, &other.journal)
            + differing(&self.left_off, &other.left_off)
            + differing(&self.news_followed, &other.news_followed)
            + differing(&self.news_muted, &other.news_muted)
            + differing(&self.removed, &other.removed)
    }

    /// Put these values into `d`, whose values were `before`. Consumes `self`
    /// to move owned maps/values directly into `d`. Returns how many changed.
    pub(super) fn apply(
        mut self,
        d: &mut UserData,
        before: &View,
        artwork: SyncArtworkMode,
    ) -> usize {
        if artwork == SyncArtworkMode::Off {
            // Strip remote art from the comparison so art-only changes from
            // other devices are not counted as applied when artwork sync is Off.
            for val in self.overrides.values_mut() {
                if let Some(o) = val {
                    clear_art_fields(o);
                    if o.is_empty() {
                        *val = None;
                    }
                }
            }
            self.overrides.retain(|_, v| v.is_some());
        }
        let changed = self.differences(before);
        d.favourites = self.favourites.into_keys().collect();
        d.hidden = self.hidden.into_keys().collect();
        d.news_followed = self.news_followed.into_keys().collect();
        d.news_muted = self.news_muted.into_keys().collect();
        d.removed = self
            .removed
            .into_iter()
            .filter_map(|(k, r)| Some((k, r?)))
            .collect();
        d.ratings = self
            .ratings
            .into_iter()
            .filter_map(|(k, s)| Some((k, s?.clamp(1, MAX_RATING))))
            .collect();
        d.play_status = self
            .play_status
            .into_iter()
            .filter_map(|(k, r)| Some((k, r?)))
            .collect();
        d.categories = self
            .category_games
            .into_iter()
            .map(|(name, games)| (name, games.into_keys().collect()))
            .collect();
        let mut local_overrides = std::mem::take(&mut d.overrides);
        let mut overrides = BTreeMap::new();
        let keys: BTreeSet<String> = local_overrides
            .keys()
            .chain(self.overrides.keys())
            .chain(self.links.keys())
            .cloned()
            .collect();
        for key in keys {
            let local = local_overrides.remove(&key).unwrap_or_default();
            let shared = self.overrides.remove(&key).flatten();
            let mut o = match artwork {
                SyncArtworkMode::Off => keep_all_local_art(shared.unwrap_or_default(), &local),
                SyncArtworkMode::LinksOnly | SyncArtworkMode::LinksAndFiles => {
                    with_local_art(shared.unwrap_or_default(), &local)
                }
            };
            o.links = self.links.remove(&key).flatten().unwrap_or_default();
            if !o.is_empty() {
                overrides.insert(key, o);
            }
        }
        d.overrides = overrides;
        d.backlog_goals = self
            .backlog_goals
            .into_iter()
            .filter_map(|(y, g)| Some((y, g?)))
            .collect();
        let mut local_smart = std::mem::take(&mut d.smart_categories);
        d.smart_categories = self
            .smart_categories
            .into_iter()
            .filter_map(|(id, c)| {
                let mut c = c?;
                c.extra.remove("collectionBanner");
                if let Some(mut prev) = local_smart.remove(&id) {
                    if c.look.music.is_none() {
                        c.look.music = prev.look.music;
                    }
                    if let Some(banner) = prev.extra.remove("collectionBanner") {
                        c.extra.insert("collectionBanner".into(), banner);
                    }
                }
                Some((id, c))
            })
            .collect();
        // A look stays only with its category; preserve local collection music.
        let mut local_looks = std::mem::take(&mut d.category_looks);
        let mut looks = BTreeMap::new();
        let look_keys: BTreeSet<String> = local_looks
            .keys()
            .chain(self.category_looks.keys())
            .filter(|name| d.categories.contains_key(*name))
            .cloned()
            .collect();
        for name in look_keys {
            let local_music = local_looks.remove(&name).and_then(|l| l.music);
            let mut look = self
                .category_looks
                .remove(&name)
                .flatten()
                .unwrap_or_default();
            if look.music.is_none() {
                look.music = local_music;
            }
            if !look.is_empty() {
                looks.insert(name, look);
            }
        }
        d.category_looks = looks;
        d.left_off = self
            .left_off
            .into_iter()
            .filter_map(|(k, l)| Some((k, l?)))
            .collect();
        d.journal = irori_services::journal::from_notes(
            self.journal
                .into_values()
                .flatten()
                .map(|n| (n.game, n.day, n.note)),
        );
        changed
    }
}

/// How many keys have different values in `a` and `b`.
pub(super) fn differing<K: Ord, T: PartialEq>(a: &BTreeMap<K, T>, b: &BTreeMap<K, T>) -> usize {
    let only_b = b.keys().filter(|k| !a.contains_key(*k)).count();
    a.iter().filter(|(k, v)| b.get(*k) != Some(*v)).count() + only_b
}

/// Whether an art override can be shown on another computer: an address on
/// the web, not a file on this one.
fn is_web(art: &Option<String>) -> bool {
    art.as_deref()
        .is_some_and(|a| a.starts_with("https://") || a.starts_with("http://"))
}

/// The part of a game's custom title, game modes, copies and art other
/// computers can use: art from files on this computer stays here.
pub fn shared_overrides(o: &GameOverrides) -> Option<GameOverrides> {
    let web = |art: &Option<String>| art.clone().filter(|_| is_web(art));
    let shared = GameOverrides {
        title: o.title.clone(),
        art_cover: web(&o.art_cover),
        art_square: web(&o.art_square),
        art_wide: web(&o.art_wide),
        art_background: web(&o.art_background),
        art_logo: web(&o.art_logo),
        art_media: web(&o.art_media),
        art_icon: web(&o.art_icon),
        cleared_art: o.cleared_art.clone(),
        game_modes: o.game_modes.clone(),
        copy_of: o.copy_of.clone(),
        default_copy: o.default_copy,
        // A register of their own.
        links: Vec::new(),
        developer: o.developer.clone(),
        publisher: o.publisher.clone(),
        genres: o.genres.clone(),
        preview_video: None,
        preview_audio: None,
        preview_audio_main_track: None,
        manual_path: None,
        hide_from_home: o.hide_from_home,
    };
    (!shared.is_empty()).then_some(shared)
}

/// `shared`, keeping art from files on this computer where `shared` sets
/// none.
fn with_local_art(shared: GameOverrides, local: &GameOverrides) -> GameOverrides {
    let pick = |s: Option<String>, l: &Option<String>| match s {
        Some(s) => Some(s),
        None => l.clone().filter(|_| !is_web(l)),
    };
    GameOverrides {
        title: shared.title,
        art_cover: pick(shared.art_cover, &local.art_cover),
        art_square: pick(shared.art_square, &local.art_square),
        art_wide: pick(shared.art_wide, &local.art_wide),
        art_background: pick(shared.art_background, &local.art_background),
        art_logo: pick(shared.art_logo, &local.art_logo),
        art_media: pick(shared.art_media, &local.art_media),
        art_icon: pick(shared.art_icon, &local.art_icon),
        cleared_art: shared.cleared_art,
        game_modes: shared.game_modes,
        copy_of: shared.copy_of,
        default_copy: shared.default_copy,
        links: Vec::new(),
        developer: shared.developer,
        publisher: shared.publisher,
        genres: shared.genres,
        preview_video: local.preview_video.clone(),
        preview_audio: local.preview_audio.clone(),
        preview_audio_main_track: local.preview_audio_main_track.clone(),
        manual_path: local.manual_path.clone(),
        hide_from_home: shared.hide_from_home,
    }
}

fn shared_category_look(look: &CategoryLook) -> Option<CategoryLook> {
    let mut shared = look.clone();
    shared.music = None;
    (!shared.is_empty()).then_some(shared)
}

fn shared_smart_category(cat: &SmartCategory) -> SmartCategory {
    let mut shared = cat.clone();
    shared.look.music = None;
    shared.extra.remove("collectionBanner");
    shared
}

/// `shared`, keeping every artwork slot from `local` untouched (used when
/// `SyncArtworkMode::Off`).
fn keep_all_local_art(shared: GameOverrides, local: &GameOverrides) -> GameOverrides {
    GameOverrides {
        title: shared.title,
        art_cover: local.art_cover.clone(),
        art_square: local.art_square.clone(),
        art_wide: local.art_wide.clone(),
        art_background: local.art_background.clone(),
        art_logo: local.art_logo.clone(),
        art_media: local.art_media.clone(),
        art_icon: local.art_icon.clone(),
        cleared_art: local.cleared_art.clone(),
        game_modes: shared.game_modes,
        copy_of: shared.copy_of,
        default_copy: shared.default_copy,
        links: Vec::new(),
        developer: shared.developer,
        publisher: shared.publisher,
        genres: shared.genres,
        preview_video: local.preview_video.clone(),
        preview_audio: local.preview_audio.clone(),
        preview_audio_main_track: local.preview_audio_main_track.clone(),
        manual_path: local.manual_path.clone(),
        hide_from_home: shared.hide_from_home,
    }
}

fn clear_art_fields(o: &mut GameOverrides) {
    o.art_cover = None;
    o.art_square = None;
    o.art_wide = None;
    o.art_background = None;
    o.art_logo = None;
    o.art_media = None;
    o.art_icon = None;
    o.cleared_art.clear();
}

/// Build the overrides view when `SyncArtworkMode::Off`: carry local non-art
/// fields while preserving any art already stored in `prev_overrides` so a
/// device with artwork sync off never publishes local art or deletes another
/// computer's art.
fn overrides_without_local_art(
    local: &BTreeMap<String, GameOverrides>,
    prev_overrides: Option<&Lww<String, Option<GameOverrides>>>,
) -> BTreeMap<String, Option<GameOverrides>> {
    let mut keys: BTreeSet<&String> = local.keys().collect();
    if let Some(prev) = prev_overrides {
        keys.extend(prev.keys());
    }
    let mut out = BTreeMap::new();
    for key in keys {
        let prev = prev_overrides
            .and_then(|p| p.get(key))
            .and_then(|r| r.value.as_ref());
        let loc = local.get(key);
        let merged = GameOverrides {
            title: loc.and_then(|o| o.title.clone()),
            art_cover: prev.and_then(|o| o.art_cover.clone()),
            art_square: prev.and_then(|o| o.art_square.clone()),
            art_wide: prev.and_then(|o| o.art_wide.clone()),
            art_background: prev.and_then(|o| o.art_background.clone()),
            art_logo: prev.and_then(|o| o.art_logo.clone()),
            art_media: prev.and_then(|o| o.art_media.clone()),
            art_icon: prev.and_then(|o| o.art_icon.clone()),
            cleared_art: prev.map(|o| o.cleared_art.clone()).unwrap_or_default(),
            game_modes: loc.and_then(|o| o.game_modes.clone()),
            copy_of: loc.and_then(|o| o.copy_of.clone()),
            default_copy: loc.map(|o| o.default_copy).unwrap_or_default(),
            links: Vec::new(),
            developer: loc.and_then(|o| o.developer.clone()),
            publisher: loc.and_then(|o| o.publisher.clone()),
            genres: loc.and_then(|o| o.genres.clone()),
            preview_video: None,
            preview_audio: None,
            preview_audio_main_track: None,
            manual_path: None,
            hide_from_home: loc.map(|o| o.hide_from_home).unwrap_or_default(),
        };
        if !merged.is_empty() {
            out.insert(key.clone(), Some(merged));
        }
    }
    out
}

/// The field rules in `data`, as the registers hold them.
pub(super) fn rules_view(data: &UserData) -> BTreeMap<String, Option<String>> {
    use irori_services::field_rules::Field;
    [Field::Genre, Field::Company]
        .into_iter()
        .flat_map(|field| {
            data.field_rules
                .of(field)
                .iter()
                .map(move |(from, to)| (format!("{}:{from}", field.id()), Some(to.clone())))
        })
        .collect()
}

/// The field rules the registers hold. A rule of a field this version
/// doesn't know stays in the registers only.
pub(super) fn rules_from(
    regs: &Lww<String, Option<String>>,
) -> irori_services::field_rules::FieldRules {
    let mut rules = irori_services::field_rules::FieldRules::default();
    for (key, reg) in regs {
        let (Some(to), Some((field, from))) = (&reg.value, key.split_once(':')) else {
            continue;
        };
        let map = match field {
            "genre" => &mut rules.genres,
            "company" => &mut rules.companies,
            _ => continue,
        };
        map.insert(from.to_string(), to.clone());
    }
    rules
}

/// The user's playtime edits in `data`, as the register holds them.
pub(super) fn adjust_view(data: &UserData) -> BTreeMap<String, Option<i64>> {
    data.playtime_adjust
        .iter()
        .filter(|(_, s)| **s != 0)
        .map(|(k, s)| (k.clone(), Some(*s)))
        .collect()
}

#[cfg(test)]
mod art_media_sync_tests {
    use super::*;

    #[test]
    fn art_media_syncs_web_urls_and_preserves_local_files() {
        let web_override = GameOverrides {
            art_media: Some("https://example.org/cart.png".into()),
            ..Default::default()
        };
        let shared = shared_overrides(&web_override).unwrap();
        assert_eq!(
            shared.art_media.as_deref(),
            Some("https://example.org/cart.png")
        );

        let local_override = GameOverrides {
            art_media: Some("/home/user/cart.png".into()),
            ..Default::default()
        };
        assert!(shared_overrides(&local_override).is_none());
        let merged = with_local_art(GameOverrides::default(), &local_override);
        assert_eq!(merged.art_media.as_deref(), Some("/home/user/cart.png"));
    }

    #[test]
    fn preview_audio_main_track_stays_local_only_across_sync_modes() {
        let local = GameOverrides {
            title: Some("Hades".into()),
            preview_audio: Some("/home/user/music/hades".into()),
            preview_audio_main_track: Some("01_No_Escape.mp3".into()),
            ..Default::default()
        };

        // Never published in shared overrides (LinksOnly / LinksAndFiles).
        let shared = shared_overrides(&local).expect("title is shared");
        assert_eq!(shared.title.as_deref(), Some("Hades"));
        assert_eq!(shared.preview_audio, None);
        assert_eq!(shared.preview_audio_main_track, None);

        // A main-track-only override produces no shared record at all.
        let main_only = GameOverrides {
            preview_audio_main_track: Some("01_No_Escape.mp3".into()),
            ..Default::default()
        };
        assert!(shared_overrides(&main_only).is_none());

        // Never published when SyncArtworkMode::Off.
        let mut local_map = BTreeMap::new();
        local_map.insert("steam:1145360".to_string(), local.clone());
        let off_view = overrides_without_local_art(&local_map, None);
        let off_shared = off_view
            .get("steam:1145360")
            .and_then(|o| o.as_ref())
            .expect("title shared when art sync off");
        assert_eq!(off_shared.preview_audio, None);
        assert_eq!(off_shared.preview_audio_main_track, None);

        // Local main track is preserved when applying remote updates under all artwork modes.
        let remote = GameOverrides {
            title: Some("Hades (Remote)".into()),
            ..Default::default()
        };
        let merged_links = with_local_art(remote.clone(), &local);
        assert_eq!(merged_links.title.as_deref(), Some("Hades (Remote)"));
        assert_eq!(
            merged_links.preview_audio.as_deref(),
            Some("/home/user/music/hades")
        );
        assert_eq!(
            merged_links.preview_audio_main_track.as_deref(),
            Some("01_No_Escape.mp3")
        );

        let merged_off = keep_all_local_art(remote, &local);
        assert_eq!(
            merged_off.preview_audio.as_deref(),
            Some("/home/user/music/hades")
        );
        assert_eq!(
            merged_off.preview_audio_main_track.as_deref(),
            Some("01_No_Escape.mp3")
        );
    }

    #[test]
    fn manual_path_stays_local_only_across_sync_modes() {
        let local = GameOverrides {
            title: Some("DOOM".into()),
            manual_path: Some("/games/doom/manual.pdf".into()),
            ..Default::default()
        };
        let shared = shared_overrides(&local).expect("title is shared");
        assert_eq!(shared.manual_path, None);

        let manual_only = GameOverrides {
            manual_path: Some("/games/doom/manual.pdf".into()),
            ..Default::default()
        };
        assert!(shared_overrides(&manual_only).is_none());

        let mut local_map = BTreeMap::new();
        local_map.insert("gog:1".to_string(), local.clone());
        let off_view = overrides_without_local_art(&local_map, None);
        assert_eq!(
            off_view
                .get("gog:1")
                .and_then(|o| o.as_ref())
                .unwrap()
                .manual_path,
            None
        );

        let remote = GameOverrides {
            title: Some("DOOM (1993)".into()),
            ..Default::default()
        };
        assert_eq!(
            with_local_art(remote.clone(), &local)
                .manual_path
                .as_deref(),
            Some("/games/doom/manual.pdf")
        );
        assert_eq!(
            keep_all_local_art(remote, &local).manual_path.as_deref(),
            Some("/games/doom/manual.pdf")
        );
    }
}
