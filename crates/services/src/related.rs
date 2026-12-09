//! Games related to one game, from what the library already knows: the same
//! series (titles that share their name before a number or subtitle), the
//! same developer or publisher, and specific shared store tags / genres
//! weighted by rarity (IDF) across the library. Nothing is fetched.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use irori_core::GameInfo;

use crate::library::LibrarySnapshot;
use crate::search::fold;
use crate::userdata::UserData;

/// Umbrella terms too broad to establish gameplay similarity on their own.
const BROAD_TERMS: &[&str] = &[
    "action",
    "adventure",
    "indie",
    "casual",
    "singleplayer",
    "single player",
    "free to play",
    "early access",
    "multiplayer",
    "great soundtrack",
    "story rich",
    "atmospheric",
    "colorful",
    "cute",
    "2d",
    "3d",
];

/// Edition words stripped when deduplicating multiple editions of one candidate.
const EDITION_WORDS: &[&str] = &[
    "remastered",
    "remake",
    "definitive",
    "edition",
    "goty",
    "complete",
    "enhanced",
    "deluxe",
    "gold",
    "ultimate",
    "anniversary",
    "special",
    "standard",
    "premium",
    "hd",
    "redux",
    "director",
    "directors",
    "cut",
    "collection",
    "trilogy",
    "bundle",
    "pack",
    "year",
    "of",
    "the",
    "game",
];

/// Why a game is related, strongest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelatedReason {
    /// The same series.
    Series,
    /// Made by the same developer (its name as the game shows it).
    Developer(String),
    /// Published by the same publisher.
    Publisher(String),
    /// Shares specific store tags (strongest first).
    Tags(Vec<String>),
    /// Shares genres; the shared ones, in the game's order.
    Genres(Vec<String>),
}

/// One related game.
#[derive(Debug, Clone)]
pub struct Related {
    pub game: Arc<GameInfo>,
    pub reason: RelatedReason,
}

fn is_broad_term(folded: &str) -> bool {
    BROAD_TERMS.contains(&folded)
}

/// Strip trademark markers and trailing edition suffixes so two editions of
/// the same game (for example "Shadow of Mordor" and "Shadow of Mordor Game
/// of the Year Edition") collapse to one canonical candidate key.
pub fn edition_key(title: &str) -> String {
    let cleaned = title.replace(['™', '®', '©'], " ");
    let folded = fold(&cleaned);
    let mut words: Vec<&str> = folded.split_whitespace().collect();
    // Repeatedly peel trailing edition phrases ("game of the year edition",
    // "director s cut", "definitive edition", "goty").
    while words.len() > 1 {
        let len = words.len();
        if len >= 4 && words.get(len - 4..len) == Some(&["game", "of", "the", "year"]) {
            words.truncate(len - 4);
            continue;
        }
        if len >= 3 && words.get(len - 3..len) == Some(&["director", "s", "cut"]) {
            words.truncate(len - 3);
            continue;
        }
        if len >= 2
            && matches!(
                words.get(len - 2..len),
                Some(&["directors", "cut" | "edition"])
                    | Some(&["director", "cut"])
                    | Some(&["definitive", "edition"])
                    | Some(&["complete", "edition"])
                    | Some(&["enhanced", "edition"])
                    | Some(&["deluxe", "edition"])
                    | Some(&["gold", "edition"])
                    | Some(&["ultimate", "edition"])
                    | Some(&["special", "edition"])
                    | Some(&["anniversary", "edition"])
                    | Some(&["goty", "edition"])
            )
        {
            words.truncate(len - 2);
            continue;
        }
        let Some(&last) = words.last() else {
            break;
        };
        let single_edition = matches!(
            last,
            "remastered"
                | "remake"
                | "definitive"
                | "edition"
                | "goty"
                | "complete"
                | "enhanced"
                | "deluxe"
                | "gold"
                | "ultimate"
                | "anniversary"
                | "hd"
                | "redux"
        );
        if single_edition {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

/// Up to `limit` games related to `game`, closest first. `genres` are the
/// game's genres when the page knows more than the library entry (its store
/// page); hidden games, DLCs, and duplicate editions are left out.
pub fn related_games(
    game: &GameInfo,
    genres: &[String],
    library: &LibrarySnapshot,
    user: &UserData,
    limit: usize,
) -> Vec<Related> {
    if limit == 0 {
        return Vec::new();
    }
    let id = game.id();
    let series = series_stem(&game.title);
    let developer = game.developer.as_deref().and_then(company);
    let publisher = game.publisher.as_deref().and_then(company);
    let own_genres: Vec<String> = if genres.is_empty() {
        game.genres.clone()
    } else {
        genres.to_vec()
    };
    let own_genre_keys: BTreeSet<String> = own_genres.iter().map(|g| fold(g)).collect();
    let own_tags: Vec<(String, String, f32)> = library
        .store_tags(game)
        .iter()
        .take(10)
        .enumerate()
        .filter_map(|(rank, raw)| {
            let key = fold(raw);
            if key.is_empty() {
                return None;
            }
            let rank_w = if rank < 3 {
                1.0
            } else if rank < 6 {
                0.75
            } else {
                0.5
            };
            Some((key, raw.to_string(), rank_w))
        })
        .collect();
    let own_edition = edition_key(&game.title);

    // Build document frequencies over visible non-DLC entries for IDF weighting.
    let mut doc_count: usize = 0;
    let mut df: HashMap<String, usize> = HashMap::new();
    for entry in &library.games {
        if entry.is_dlc || user.hidden.contains(&entry.id().key()) {
            continue;
        }
        doc_count += 1;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for tag in library.store_tags(entry).iter().take(10) {
            let k = fold(tag);
            if !k.is_empty() && seen.insert(k.clone()) {
                *df.entry(k).or_insert(0) += 1;
            }
        }
        for genre in &entry.genres {
            let k = fold(genre);
            if !k.is_empty() && seen.insert(k.clone()) {
                *df.entry(k).or_insert(0) += 1;
            }
        }
    }
    let idf_for = |term: &str| -> f32 {
        let freq = df.get(term).copied().unwrap_or(1) as f32;
        let n = doc_count.max(1) as f32;
        // Down-weight terms appearing in >35% of larger libraries.
        if doc_count >= 12 && freq / n > 0.35 {
            return 0.15;
        }
        ((n + 1.0) / (freq + 1.0)).ln().clamp(0.25, 3.0)
    };

    struct Scored {
        score: u32,
        specific_hits: usize,
        installed: bool,
        playtime: u64,
        rating: u8,
        canonical: String,
        related: Related,
    }

    let mut candidates: Vec<Scored> = library
        .games
        .iter()
        .filter(|g| !g.is_dlc && g.id() != id && !user.hidden.contains(&g.id().key()))
        .filter_map(|other| {
            let canonical = edition_key(&other.title);
            if canonical == own_edition {
                return None;
            }
            let same_series = series
                .as_deref()
                .zip(series_stem(&other.title))
                .is_some_and(|(a, b)| same_series(a, &b));
            let same_dev =
                developer.is_some() && other.developer.as_deref().and_then(company) == developer;
            let same_pub =
                publisher.is_some() && other.publisher.as_deref().and_then(company) == publisher;

            // Specific store_tags overlap (IDF + rank weighted).
            let mut shared_tags: Vec<(f32, String)> = Vec::new();
            let other_tags = library.store_tags(other);
            if !own_tags.is_empty() && !other_tags.is_empty() {
                let other_tag_ranks: HashMap<String, f32> = other_tags
                    .iter()
                    .take(10)
                    .enumerate()
                    .map(|(rank, raw)| {
                        let w = if rank < 3 {
                            1.0
                        } else if rank < 6 {
                            0.75
                        } else {
                            0.5
                        };
                        (fold(raw), w)
                    })
                    .collect();
                for (key, raw, own_w) in &own_tags {
                    if let Some(&other_w) = other_tag_ranks.get(key) {
                        if is_broad_term(key) {
                            continue;
                        }
                        let weight = idf_for(key) * (*own_w + other_w) * 0.5;
                        shared_tags.push((weight, raw.clone()));
                    }
                }
            }
            irori_core::util::sort_by(&mut shared_tags, |a, b| b.0.total_cmp(&a.0));
            let tag_weight: f32 = shared_tags.iter().take(4).map(|(w, _)| *w).sum();
            let strong_tags = shared_tags.len() >= 2 && tag_weight >= 1.2;

            // Genre overlap: reject broad-only pairs (such as Action + Adventure).
            let shared_genres: Vec<String> = if own_genre_keys.is_empty() {
                Vec::new()
            } else {
                let theirs: BTreeSet<String> = other.genres.iter().map(|g| fold(g)).collect();
                own_genres
                    .iter()
                    .filter(|g| theirs.contains(&fold(g)))
                    .cloned()
                    .collect()
            };
            let specific_genres = shared_genres
                .iter()
                .filter(|g| !is_broad_term(&fold(g)))
                .count();
            let genre_match = !shared_genres.is_empty()
                && specific_genres >= 1
                && (shared_genres.len() >= 2
                    || own_genre_keys.len() == 1
                    || other.genres.len() == 1);

            let mut score: u32 = 0;
            if same_series {
                score += 140;
            }
            if same_dev {
                score += 55;
            }
            if same_pub && (same_series || same_dev || strong_tags || genre_match) {
                score += 18;
            } else if same_pub && !same_dev {
                // Standalone publisher match scores below strong gameplay matches.
                score += 22;
            }
            if strong_tags {
                score += (tag_weight * 14.0).round().min(50.0) as u32;
            } else if genre_match && own_tags.is_empty() {
                // Fallback to specific genres only when store_tags are absent.
                score += (10 * specific_genres.min(3)) as u32 + 6;
            } else if genre_match {
                score += (6 * specific_genres.min(2)) as u32;
            }

            // Require either a factual tie (series/dev/pub), strong tag match,
            // or specific genre match when tags are missing.
            let qualified = same_series
                || same_dev
                || same_pub
                || strong_tags
                || (genre_match && own_tags.is_empty());
            if !qualified || score == 0 {
                return None;
            }

            let reason = if same_series {
                RelatedReason::Series
            } else if same_dev {
                RelatedReason::Developer(game.developer.clone().unwrap_or_default())
            } else if strong_tags {
                RelatedReason::Tags(shared_tags.iter().take(2).map(|(_, t)| t.clone()).collect())
            } else if same_pub {
                RelatedReason::Publisher(game.publisher.clone().unwrap_or_default())
            } else {
                RelatedReason::Genres(shared_genres)
            };

            let playtime = user
                .playtime
                .get(&other.id().key())
                .map_or(0, |r| r.total_minutes);
            Some(Scored {
                score,
                specific_hits: shared_tags.len() + specific_genres,
                installed: other.is_installed,
                playtime,
                rating: library.rating(other).unwrap_or(0),
                canonical,
                related: Related {
                    game: other.clone(),
                    reason,
                },
            })
        })
        .collect();

    // Sort strongest first, breaking ties by personal relevance instead of A..Z.
    irori_core::util::sort_by(&mut candidates, |a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.specific_hits.cmp(&a.specific_hits))
            .then_with(|| b.installed.cmp(&a.installed))
            .then_with(|| b.playtime.cmp(&a.playtime))
            .then_with(|| b.rating.cmp(&a.rating))
            .then_with(|| a.related.game.sort_title.cmp(&b.related.game.sort_title))
    });

    // Deduplicate edition variants among candidates, keeping the highest-ranked copy.
    let mut seen_editions: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::with_capacity(limit);
    for item in candidates {
        if seen_editions.insert(item.canonical) {
            out.push(item.related);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// The series part of a title: folded, without a leading article, cut
/// before a subtitle (`:`, `–`, `—`, ` - `) and without trailing sequel numbers
/// or edition words. `None` when too little is left to compare.
pub fn series_stem(title: &str) -> Option<String> {
    let cleaned = title.replace(['™', '®', '©'], " ");
    let cut = cleaned
        .split([':', '–', '—'])
        .next()
        .unwrap_or(&cleaned)
        .split(" - ")
        .next()
        .unwrap_or(&cleaned);
    let folded = fold(cut);
    let mut words: Vec<&str> = folded.split_whitespace().collect();
    if matches!(words.first(), Some(&("the" | "a" | "an"))) && words.len() > 1 {
        words.remove(0);
    }
    while let Some(last) = words.last() {
        let number = last.chars().all(|c| c.is_ascii_digit())
            || (words.len() > 1
                && last.len() <= 4
                && last.chars().all(|c| matches!(c, 'i' | 'v' | 'x')));
        if words.len() > 1 && (number || EDITION_WORDS.contains(last)) {
            words.pop();
        } else {
            break;
        }
    }
    let stem = words.join(" ");
    (stem.chars().filter(|c| c.is_alphanumeric()).count() >= 4).then_some(stem)
}

/// Whether two series stems are one series: equal, or one is the other's
/// first words ("doom" and "doom eternal").
fn same_series(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (long.starts_with(short) && long.as_bytes().get(short.len()) == Some(&b' '))
}

/// A company name for comparing: folded, without legal suffixes.
fn company(name: &str) -> Option<String> {
    // "S.A." and "SA" are one suffix.
    let folded = fold(&name.replace('.', ""));
    let mut words: Vec<&str> = folded.split(' ').collect();
    const SUFFIX: &[&str] = &[
        "inc",
        "ltd",
        "llc",
        "gmbh",
        "co",
        "corp",
        "corporation",
        "sa",
        "srl",
        "ab",
        "bv",
        "oy",
        "kk",
        "limited",
        "entertainment",
        "games",
        "studios",
        "studio",
        "interactive",
    ];
    while words.len() > 1 && words.last().is_some_and(|w| SUFFIX.contains(w)) {
        words.pop();
    }
    let name = words.join(" ");
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(app: &str, title: &str, f: impl FnOnce(&mut GameInfo)) -> Arc<GameInfo> {
        let mut g = GameInfo {
            app_name: app.into(),
            title: title.into(),
            ..Default::default()
        };
        f(&mut g);
        Arc::new(g.finalize())
    }

    fn library(games: Vec<Arc<GameInfo>>) -> LibrarySnapshot {
        let mut s = LibrarySnapshot::default();
        s.games = games;
        s
    }

    #[test]
    fn series_stems() {
        assert_eq!(
            series_stem("The Witcher 3: Wild Hunt").as_deref(),
            Some("witcher")
        );
        assert_eq!(series_stem("The Witcher 2").as_deref(), Some("witcher"));
        assert_eq!(series_stem("Dark Souls III").as_deref(), Some("dark souls"));
        assert_eq!(
            series_stem("Dark Souls: Remastered").as_deref(),
            Some("dark souls")
        );
        assert_eq!(series_stem("Half-Life 2").as_deref(), Some("half life"));
        assert_eq!(
            series_stem("Mass Effect Legendary Edition").as_deref(),
            Some("mass effect legendary")
        );
        assert_eq!(series_stem("Ys"), None);
        assert!(same_series("doom", "doom eternal"));
        assert!(!same_series("dark", "darksiders"));
    }

    #[test]
    fn edition_key_collapses_goty_and_remastered_variants() {
        assert_eq!(
            edition_key("Middle-earth™: Shadow of Mordor™"),
            edition_key("Middle-earth™: Shadow of Mordor™ Game of the Year Edition")
        );
        assert_ne!(
            edition_key("Middle-earth™: Shadow of Mordor™"),
            edition_key("Middle-earth™: Shadow of War™")
        );
    }

    #[test]
    fn ranks_series_then_studio_then_genres() {
        let me = game("w3", "The Witcher 3: Wild Hunt", |g| {
            g.developer = Some("CD PROJEKT RED".into());
            g.publisher = Some("CD PROJEKT S.A.".into());
            g.genres = vec!["RPG".into(), "Open world".into(), "Action".into()];
        });
        let games = vec![
            me.clone(),
            game("w2", "The Witcher 2: Assassins of Kings", |_| {}),
            game("cp", "Cyberpunk 2077", |g| {
                g.developer = Some("CD Projekt Red".into());
                g.publisher = Some("CD Projekt SA".into());
            }),
            game("gw", "Gwent", |g| {
                g.publisher = Some("CD PROJEKT S.A.".into())
            }),
            game("sk", "Skyrim", |g| {
                g.genres = vec!["RPG".into(), "Open World".into()];
            }),
            // One shared broad genre is not enough.
            game("dm", "Doom", |g| {
                g.genres = vec!["Action".into(), "Shooter".into()]
            }),
            game("hidden", "The Witcher Enhanced Edition", |_| {}),
        ];
        let lib = library(games);
        let mut user = UserData::default();
        user.hidden.insert(
            GameInfo {
                app_name: "hidden".into(),
                ..Default::default()
            }
            .id()
            .key(),
        );
        let related = related_games(&me, &[], &lib, &user, 10);
        let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "The Witcher 2: Assassins of Kings",
                "Cyberpunk 2077",
                "Skyrim",
                "Gwent"
            ]
        );
        assert_eq!(related[0].reason, RelatedReason::Series);
        assert_eq!(
            related[1].reason,
            RelatedReason::Developer("CD PROJEKT RED".into())
        );
        assert_eq!(
            related[2].reason,
            RelatedReason::Genres(vec!["RPG".into(), "Open world".into()])
        );
        assert_eq!(
            related[3].reason,
            RelatedReason::Publisher("CD PROJEKT S.A.".into())
        );
        // The page's richer genres take over the entry's.
        let more = related_games(&me, &["Shooter".into(), "Action".into()], &lib, &user, 10);
        assert!(more.iter().any(|r| r.game.title == "Doom"));
    }

    #[test]
    fn rejects_broad_action_adventure_noise_and_deduplicates_editions() {
        let me = game("sow", "Middle-earth™: Shadow of War™", |g| {
            g.genres = vec!["Action".into(), "Adventure".into()];
            g.store_tags = vec![
                "Open World".into(),
                "Stealth".into(),
                "Dark Fantasy".into(),
                "Action".into(),
            ];
        });
        let games = vec![
            me.clone(),
            game("som1", "Middle-earth™: Shadow of Mordor™", |g| {
                g.is_installed = false;
            }),
            game(
                "som2",
                "Middle-earth™: Shadow of Mordor™ Game of the Year Edition",
                |g| {
                    g.is_installed = true;
                },
            ),
            game(
                "som_dlc",
                "Middle-earth™: Shadow of War™ Season Pass",
                |g| {
                    g.is_dlc = true;
                },
            ),
            // Broad-only Action + Adventure noise must NOT match.
            game("gunk", "The Gunk", |g| {
                g.genres = vec!["Action".into(), "Adventure".into()];
                g.store_tags = vec!["Action".into(), "Adventure".into(), "Indie".into()];
            }),
            // Genuine specific tag match MUST rank cleanly.
            game("ac", "Assassin's Creed Origins", |g| {
                g.genres = vec!["Action".into(), "Adventure".into()];
                g.store_tags = vec!["Open World".into(), "Stealth".into(), "Parkour".into()];
            }),
        ];
        let lib = library(games);
        let user = UserData::default();
        let related = related_games(&me, &[], &lib, &user, 4);
        let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Middle-earth™: Shadow of Mordor™ Game of the Year Edition",
                "Assassin's Creed Origins"
            ]
        );
        assert_eq!(related[0].reason, RelatedReason::Series);
        assert!(matches!(related[1].reason, RelatedReason::Tags(_)));
    }
}
