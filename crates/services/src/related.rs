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

mod taxonomy;
use taxonomy::{
    gameplay_family, is_broad_term, is_dark_mood, is_exclusive_primary_family, is_genre_pillar,
    is_lighthearted_mood, is_mood_term, is_ultra_specific_family, is_umbrella_genre,
};

/// Collect up to 6 distinct non-broad gameplay terms from the top 16 raw Steam
/// tags (not double-charging synonyms of the same gameplay family such as
/// "Open World" + "Sandbox", and never letting mood tags steal gameplay slots).
/// Scanning 16 raw tags ensures co-op games whose top 10 tags contain 5-6
/// broad labels ("Co-op", "Local Co-Op", "Online Co-Op", "Singleplayer",
/// "Action", "Adventure") still reach their real subgenres ("Physics",
/// "Collectathon", "3D Platformer").
const TOP_STEAM_TAGS: usize = 6;
const MAX_RAW_STEAM_TAGS: usize = 16;

/// Unified gameplay term extracted from a game's Top 6 Steam tags (or specific
/// genres when Steam tags are unavailable).
struct GameTerm {
    key: String,
    raw: String,
    family: Option<&'static str>,
    rank: usize,
    weight: f32,
    from_tag: bool,
}

fn collect_terms(
    game: &GameInfo,
    extra_genres: &[String],
    library: &LibrarySnapshot,
) -> (Vec<GameTerm>, bool) {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let store_tags = library.store_tags(game);
    // Prefer Steam's top community-voted tags when present (unless the caller
    // supplied an explicit genre list override). Filter out broad labels
    // before capping at `TOP_STEAM_TAGS`, scanning at most `MAX_RAW_STEAM_TAGS`.
    if !store_tags.is_empty() && extra_genres.is_empty() {
        let mut core_slots = 0usize;
        let mut seen_families: BTreeSet<&'static str> = BTreeSet::new();
        for (raw_idx, raw) in store_tags.iter().take(MAX_RAW_STEAM_TAGS).enumerate() {
            let key = fold(raw);
            if key.is_empty() || is_broad_term(&key) || !seen.insert(key.clone()) {
                continue;
            }
            let mood = is_mood_term(&key);
            let family = gameplay_family(&key);
            let rank = if mood {
                raw_idx
            } else {
                if core_slots >= TOP_STEAM_TAGS {
                    continue;
                }
                let r = core_slots;
                if family.is_none_or(|f| seen_families.insert(f)) {
                    core_slots += 1;
                }
                r
            };
            let weight = if rank < 3 { 1.0 } else { 0.72 };
            out.push(GameTerm {
                key,
                raw: raw.to_string(),
                family,
                rank,
                weight,
                from_tag: true,
            });
        }
        return (out, true);
    }
    let genres = if extra_genres.is_empty() {
        game.genres.as_slice()
    } else {
        extra_genres
    };
    for (rank, raw) in genres.iter().enumerate() {
        let key = fold(raw);
        if key.is_empty() || is_broad_term(&key) || !seen.insert(key.clone()) {
            continue;
        }
        let family = gameplay_family(&key);
        out.push(GameTerm {
            key,
            raw: raw.clone(),
            family,
            rank,
            weight: 0.9,
            from_tag: false,
        });
    }
    (out, false)
}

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

/// Strip trademark markers and trailing edition suffixes so two editions of
/// the same game (for example "Shadow of Mordor" and "Shadow of Mordor Game
/// of the Year Edition") collapse to one canonical candidate key.
pub(crate) fn edition_key(title: &str) -> String {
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

fn game_developer(game: &GameInfo) -> Option<&str> {
    game.developer
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            game.extra
                .as_ref()
                .and_then(|e| e.developers.first().map(String::as_str))
                .filter(|s| !s.trim().is_empty())
        })
}

fn primary_specific_family(terms: &[GameTerm]) -> Option<&'static str> {
    terms
        .iter()
        .find(|t| !is_mood_term(&t.key) && !is_umbrella_genre(&t.key) && t.family.is_some())
        .and_then(|t| t.family)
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
    let dev_display = game_developer(game);
    let developer = dev_display.and_then(company);
    let publisher = game.publisher.as_deref().and_then(company);
    let (own_terms, own_has_tags) = collect_terms(game, genres, library);
    let own_core_count = own_terms.iter().filter(|t| !is_mood_term(&t.key)).count();
    let own_primary_family = primary_specific_family(&own_terms);
    let own_families: BTreeSet<&'static str> = own_terms
        .iter()
        .filter(|t| !is_mood_term(&t.key))
        .filter_map(|t| t.family)
        .collect();
    let own_light = own_terms.iter().any(|t| is_lighthearted_mood(&t.key));
    let own_dark = own_terms.iter().any(|t| is_dark_mood(&t.key));
    let own_edition = edition_key(&game.title);

    // Build document frequencies over visible non-DLC entries for IDF weighting
    // (tracking both exact terms and canonical gameplay families).
    let mut doc_count: usize = 0;
    let mut df: HashMap<String, usize> = HashMap::new();
    let mut family_df: HashMap<&'static str, usize> = HashMap::new();
    for entry in &library.games {
        if entry.is_dlc || user.hidden.contains(&entry.id().key()) {
            continue;
        }
        doc_count += 1;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut seen_fam: BTreeSet<&'static str> = BTreeSet::new();
        let (terms, _) = collect_terms(entry, &[], library);
        for term in terms {
            if seen.insert(term.key.clone()) {
                *df.entry(term.key).or_insert(0) += 1;
            }
            if let Some(fam) = term.family
                && seen_fam.insert(fam)
            {
                *family_df.entry(fam).or_insert(0) += 1;
            }
        }
    }
    let idf_for = |freq: usize| -> f32 {
        let freq = freq.max(1) as f32;
        let n = doc_count.max(1) as f32;
        if doc_count >= 12 && freq / n > 0.35 {
            return 0.2;
        }
        ((n + 1.0) / (freq + 1.0)).ln().clamp(0.35, 3.0)
    };

    struct CoreHit {
        weight: f32,
        label: String,
        from_tag: bool,
        non_umbrella: bool,
        ultra_top4: bool,
        family: Option<&'static str>,
    }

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
                developer.is_some() && game_developer(other).and_then(company) == developer;
            let same_pub =
                publisher.is_some() && other.publisher.as_deref().and_then(company) == publisher;

            let (other_terms, other_has_tags) = collect_terms(other, &[], library);
            let other_core_count = other_terms.iter().filter(|t| !is_mood_term(&t.key)).count();
            let other_primary_family = primary_specific_family(&other_terms);
            let other_light = other_terms.iter().any(|t| is_lighthearted_mood(&t.key));
            let other_dark = other_terms.iter().any(|t| is_dark_mood(&t.key));
            let other_by_key: HashMap<&str, &GameTerm> =
                other_terms.iter().map(|t| (t.key.as_str(), t)).collect();
            let mut other_by_family: HashMap<&'static str, &GameTerm> = HashMap::new();
            for t in &other_terms {
                if let Some(fam) = t.family
                    && !is_mood_term(&t.key)
                {
                    other_by_family.entry(fam).or_insert(t);
                }
            }

            let mut core_hits: Vec<CoreHit> = Vec::new();
            let mut matched_families: BTreeSet<&'static str> = BTreeSet::new();
            let mut mood_hits: usize = 0;

            for own in &own_terms {
                if is_mood_term(&own.key) {
                    if other_by_key.contains_key(own.key.as_str()) {
                        mood_hits += 1;
                    }
                    continue;
                }
                if let Some(their) = other_by_key.get(own.key.as_str()) {
                    let freq = df.get(&own.key).copied().unwrap_or(1);
                    let weight = idf_for(freq) * (own.weight + their.weight) * 0.5;
                    let non_umbrella = !is_umbrella_genre(&own.key);
                    let ultra_top4 = own.rank < 4
                        && their.rank < 4
                        && own.family.is_some_and(is_ultra_specific_family);
                    // Never double-count two synonyms of the same gameplay
                    // family (such as "Action Roguelike" and "Roguelite") as
                    // two independent gameplay matches.
                    if let Some(fam) = own.family
                        && !matched_families.insert(fam)
                    {
                        continue;
                    }
                    core_hits.push(CoreHit {
                        weight,
                        label: own.raw.clone(),
                        from_tag: own.from_tag || their.from_tag,
                        non_umbrella,
                        ultra_top4,
                        family: own.family,
                    });
                } else if let Some(fam) = own.family
                    && !matched_families.contains(fam)
                    && let Some(their) = other_by_family.get(fam)
                {
                    let freq = family_df.get(fam).copied().unwrap_or(1);
                    let weight = idf_for(freq) * (own.weight + their.weight) * 0.44;
                    let non_umbrella =
                        !is_umbrella_genre(&own.key) && !is_umbrella_genre(&their.key);
                    let ultra_top4 =
                        own.rank < 4 && their.rank < 4 && is_ultra_specific_family(fam);
                    matched_families.insert(fam);
                    core_hits.push(CoreHit {
                        weight,
                        label: own.raw.clone(),
                        from_tag: own.from_tag || their.from_tag,
                        non_umbrella,
                        ultra_top4,
                        family: Some(fam),
                    });
                }
            }

            irori_core::util::sort_by(&mut core_hits, |a, b| b.weight.total_cmp(&a.weight));
            let core_weight: f32 = core_hits.iter().take(4).map(|h| h.weight).sum();
            let has_non_umbrella = core_hits.iter().any(|h| h.non_umbrella);
            let has_ultra_top4 = core_hits.iter().any(|h| h.ultra_top4);
            let has_genre_pillar = core_hits
                .iter()
                .any(|h| h.family.is_some_and(is_genre_pillar));
            let tone_clash =
                (own_dark && other_light && !own_light) || (own_light && other_dark && !own_dark);
            let both_genre_only = !own_has_tags && !other_has_tags;
            let exclusive_mismatch = other_primary_family
                .is_some_and(|fam| is_exclusive_primary_family(fam) && !own_families.contains(fam));
            let genre_with_context = core_hits.len() >= 2
                && has_genre_pillar
                && !tone_clash
                && (mood_hits >= 1
                    || core_hits.len() >= 3
                    || matched_families.contains("open_world"));
            let strong_gameplay = ((core_hits.len() >= 2
                && (has_non_umbrella || genre_with_context || both_genre_only)
                && core_weight >= 0.55)
                || has_ultra_top4
                || (both_genre_only
                    && core_hits.len() == 1
                    && (own_core_count == 1 || other_core_count == 1)))
                && (!exclusive_mismatch || has_ultra_top4);

            let mut score: u32 = 0;
            if same_series {
                score += 140;
            }
            if same_dev {
                score += 55;
            }
            if same_pub && (same_series || same_dev || strong_gameplay) {
                score += 18;
            } else if same_pub && !same_dev {
                score += 22;
            }
            if strong_gameplay {
                let dice = (2.0 * core_hits.len() as f32)
                    / (own_core_count + other_core_count).max(1) as f32;
                let precision_factor = (0.65 + 0.55 * dice).clamp(0.65, 1.2);
                let base = (core_weight * 16.0 * precision_factor)
                    .round()
                    .clamp(14.0, 56.0) as u32;
                let multi_bonus = if core_hits.len() >= 2 { 10 } else { 0 };
                let primary_bonus = match (own_primary_family, other_primary_family) {
                    (Some(a), Some(b)) if a == b => 14,
                    _ => 0,
                };
                let mood_bonus = (mood_hits.min(3) * 4) as u32;
                let gameplay_score = (base + multi_bonus + primary_bonus + mood_bonus)
                    .saturating_sub(if tone_clash { 8 } else { 0 });
                score += gameplay_score;
            }

            let qualified = same_series || same_dev || same_pub || strong_gameplay;
            if !qualified || score == 0 {
                return None;
            }

            let reason = if same_series {
                RelatedReason::Series
            } else if same_dev {
                RelatedReason::Developer(dev_display.unwrap_or_default().to_string())
            } else if strong_gameplay {
                let any_tag = own_has_tags && core_hits.iter().take(2).any(|h| h.from_tag);
                let labels: Vec<String> =
                    core_hits.iter().take(2).map(|h| h.label.clone()).collect();
                if any_tag {
                    RelatedReason::Tags(labels)
                } else {
                    RelatedReason::Genres(labels)
                }
            } else {
                RelatedReason::Publisher(game.publisher.clone().unwrap_or_default())
            };

            let playtime = user
                .playtime
                .get(&other.id().key())
                .map_or(0, |r| r.total_minutes);
            Some(Scored {
                score,
                specific_hits: core_hits.len() + mood_hits,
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
pub(crate) fn series_stem(title: &str) -> Option<String> {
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
mod tests;
