//! Library search that forgives typos.
//!
//! A [`SearchIndex`] folds every game's title, alternative titles (the store
//! title behind a renamed game, the folder name), developer and publisher
//! once per library revision: lower case, accents and punctuation dropped,
//! Roman numerals also read as digits ("III" is "3"), and the initials of
//! each title ("gta" finds "Grand Theft Auto"). A query is folded the same
//! way and each game gets a score; matches rank exact, then prefix, then
//! word, then fuzzy (typos and abbreviations), titles before people.
//!
//! A query may also hold `mode:` terms ([`ParsedQuery`]): `mode:coop`
//! keeps games played in co-op, `mode:local,online` games with either, and
//! several terms must all hold. `tag:` terms work the same way on Steam's
//! user tags (`tag:puzzle`, `tag:open-world,roguelike`; spaces, hyphens and
//! case don't matter). `category:` terms keep the games in a manual
//! category and `smart:` terms those in a smart category, named the same
//! loose way (`category:story-games`; a name's start is enough when no name
//! is whole, `smart:unplay`). The rest of the query is searched as text.

pub use irori_service_types::search_fold::fold;
use irori_service_types::search_fold::{
    allowed_typos, ascii_alnum_mask, is_ascii_subseq_ci, is_digit_code, other_spelling,
    other_spelling_code, spelling_from_code, split_camel, tag_key_starts_with,
    word_distance_with_mask,
};

/// Fast zero-alloc check matching `irori_extras::title_match::fold_words(raw).join(" ") == expected`
/// for ASCII titles, falling back to `fold_words` for non-ASCII or long words.
pub fn steam_folded_title_matches(raw: &str, expected: &str) -> bool {
    irori_service_types::search_fold::steam_folded_title_matches_with(raw, expected, |s| {
        irori_extras::title_match::fold_words(s).join(" ")
    })
}

use fuzzy_matcher::FuzzyMatcher as _;
use fuzzy_matcher::skim::SkimMatcherV2;
use irori_core::{GameInfo, GameMode};
use std::sync::Arc;

/// How well a query matched one field, best last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchTier {
    /// Every query word is within a typo or two of a word, or the query's
    /// letters appear in order.
    Fuzzy,
    /// Every query word starts a word of the field, in any order (or the
    /// query is a prefix of the initials).
    Word,
    /// The field starts with the query.
    Prefix,
    /// The field is the query.
    Exact,
}

/// Compact word byte range in [`FoldedField::text`] plus encoded sequel alternate spelling.
#[derive(Debug, Clone, Copy)]
struct WordSpan {
    start: u32,
    len: u16,
    alt: u8,
}

impl WordSpan {
    fn slice(self, text: &str) -> &str {
        let start = self.start as usize;
        let end = start.saturating_add(usize::from(self.len));
        text.get(start..end).unwrap_or("")
    }

    fn alt(self) -> Option<&'static str> {
        spelling_from_code(self.alt)
    }
}

/// One searchable text, folded (lower case, accents dropped, Roman numerals
/// also read as digits, and title initials computed).
#[derive(Debug, Clone, Default)]
pub struct FoldedField {
    /// Folded text, words separated by one space.
    text: String,
    /// The text with Roman numerals read as digits, when different from `text`.
    digits: Option<Box<str>>,
    /// Each word's byte range in `text`, with its encoded alternate spelling
    /// (Roman numeral ↔ digits).
    words: Box<[WordSpan]>,
    /// First letter of each word, numbers kept whole ("rdr2").
    initials: Box<str>,
    /// Byte offset into `text` past a leading English article, or 0.
    bare_offset: u8,
}

impl FoldedField {
    /// Fold `raw`; `None` when nothing searchable is left.
    pub fn new(raw: &str) -> Option<Self> {
        let text = fold(raw);
        if text.is_empty() {
            return None;
        }
        let bare_offset = ["the ", "a ", "an "]
            .iter()
            .find_map(|a| text.starts_with(a).then_some(a.len() as u8))
            .unwrap_or(0);
        let word_count = text.bytes().filter(|&b| b == b' ').count() + 1;
        let mut words = Vec::with_capacity(word_count);
        let mut initials = if word_count > 1 {
            String::with_capacity(word_count)
        } else {
            String::new()
        };
        let mut digits: Option<String> = None;
        let mut offset = 0usize;
        for (ix, w) in text.split(' ').enumerate() {
            let end = offset + w.len();
            let alt_code = other_spelling_code(w, ix);
            let alt = spelling_from_code(alt_code);
            let roman_digit = is_digit_code(alt_code).then_some(alt).flatten();
            if let Some(out) = digits.as_mut() {
                out.push(' ');
                out.push_str(roman_digit.unwrap_or(w));
            } else if let Some(d) = roman_digit {
                let mut s = String::with_capacity(text.len());
                s.push_str(text.get(..offset).unwrap_or(""));
                s.push_str(d);
                digits = Some(s);
            }
            if word_count > 1 && !matches!(w, "the" | "a" | "an" | "of" | "and") {
                if w.bytes().all(|b| b.is_ascii_digit()) {
                    initials.push_str(w);
                } else if let Some(d) = alt {
                    initials.push_str(d);
                } else if let Some(c) = w.chars().next() {
                    initials.push(c);
                }
            }
            if let (Ok(start), Ok(len)) = (u32::try_from(offset), u16::try_from(w.len())) {
                words.push(WordSpan {
                    start,
                    len,
                    alt: alt_code,
                });
            }
            offset = end + 1;
        }
        Some(Self {
            text,
            digits: digits.map(String::into_boxed_str),
            words: words.into_boxed_slice(),
            initials: initials.into_boxed_str(),
            bare_offset,
        })
    }

    /// The folded text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The best tier `query` reaches here, with the typos it took.
    pub fn matches(&self, query: &Query) -> Option<(MatchTier, u32)> {
        self.matches_with(query, true)
    }

    fn matches_with(&self, query: &Query, allow_fuzzy: bool) -> Option<(MatchTier, u32)> {
        let bare = self
            .text
            .get(usize::from(self.bare_offset)..)
            .unwrap_or(&self.text);
        let digits = self.digits.as_deref().unwrap_or(&self.text);
        let check_digits = self.digits.is_some() || query.has_digits;
        if self.text == query.text
            || (self.bare_offset != 0 && bare == query.text)
            || (check_digits && digits == query.digits)
        {
            return Some((MatchTier::Exact, 0));
        }
        if self.text.starts_with(&query.text)
            || (self.bare_offset != 0 && bare.starts_with(&query.text))
            || (check_digits && digits.starts_with(&query.digits))
        {
            return Some((MatchTier::Prefix, 0));
        }
        let word_start = |q: &str| {
            self.words
                .iter()
                .any(|&w| w.slice(&self.text).starts_with(q) || w.alt() == Some(q))
        };
        if query.words.iter().all(|q| word_start(q))
            || (query.words.len() == 1
                && query.text.len() >= 2
                && self.words.len() > 1
                && self.initials.starts_with(&query.text))
        {
            return Some((MatchTier::Word, 0));
        }
        if !allow_fuzzy || !query.fuzzy_allowed {
            return None;
        }
        let mut typos = 0;
        for (q, (&allowed, &q_mask)) in query
            .words
            .iter()
            .zip(query.word_allowed.iter().zip(&query.word_masks))
        {
            typos += self
                .words
                .iter()
                .filter_map(|&w| word_distance_with_mask(q, q_mask, w.slice(&self.text), allowed))
                .min()?;
        }
        Some((MatchTier::Fuzzy, typos))
    }

    /// Whether every folded word of `query` occurs anywhere in this field
    /// (catches mid-word matches like "hud" in "mangohud" or "sync" in "fsync").
    pub fn contains_all_words(&self, query: &Query) -> bool {
        !query.words.is_empty()
            && query.words.iter().all(|q| {
                self.text.contains(q.as_str())
                    || self
                        .digits
                        .as_deref()
                        .is_some_and(|d| d.contains(q.as_str()))
            })
    }
}

/// One game's folded fields.
#[derive(Debug, Clone, Default)]
struct Entry {
    title: Option<FoldedField>,
    /// The original title, alternative titles and folder name.
    alt: Box<[FoldedField]>,
    /// Developer and publisher.
    people: Box<[FoldedField]>,
}

/// A folded query, ready to score many games.
#[derive(Debug, Clone)]
pub struct Query {
    text: String,
    /// The text with Roman numerals read as digits.
    digits: String,
    has_digits: bool,
    is_ascii: bool,
    words: Vec<String>,
    /// Precomputed typo budget per word (`allowed_typos`).
    word_allowed: Vec<u32>,
    /// Precomputed 36-bit ASCII alnum presence mask per word (`0` if non-ASCII).
    word_masks: Vec<u64>,
    /// True when every query word has `allowed_typos > 0`.
    fuzzy_allowed: bool,
}

impl Query {
    /// Fold `raw`; `None` when nothing searchable is left.
    pub fn new(raw: &str) -> Option<Self> {
        let text = fold(raw);
        if text.is_empty() {
            return None;
        }
        let is_ascii = text.is_ascii();
        let words: Vec<String> = text.split(' ').map(str::to_string).collect();
        let word_allowed: Vec<u32> = words.iter().map(|w| allowed_typos(w)).collect();
        let word_masks: Vec<u64> = words
            .iter()
            .map(|w| {
                if w.is_ascii() {
                    ascii_alnum_mask(w.as_bytes())
                } else {
                    0
                }
            })
            .collect();
        let fuzzy_allowed = word_allowed.iter().all(|&a| a > 0);
        let mut has_digits = false;
        let digits = words
            .iter()
            .enumerate()
            .map(|(ix, w)| match other_spelling(w, ix) {
                Some(d) if d.bytes().all(|b| b.is_ascii_digit()) => {
                    has_digits = true;
                    d
                }
                _ => w.as_str(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        Some(Self {
            text,
            digits,
            has_digits,
            is_ascii,
            words,
            word_allowed,
            word_masks,
            fuzzy_allowed,
        })
    }

    /// The folded query string.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Individual folded words of the query.
    pub fn words(&self) -> &[String] {
        &self.words
    }
}

/// A query split into its text and its `mode:` terms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    /// What is left to search as text.
    pub text: String,
    /// One entry per `mode:` term: the modes it names, any of which a game
    /// must have.
    pub modes: Vec<Vec<GameMode>>,
    /// One entry per `tag:` term: the tags it names ([`tag_key`]), any of
    /// which a game must have.
    pub tags: Vec<Vec<String>>,
    /// One entry per `-tag:` term: the tags it names ([`tag_key`]), none of
    /// which a game may have.
    pub excluded_tags: Vec<Vec<String>>,
    /// One entry per `exo:` term: the eXo collections it names ([`tag_key`]),
    /// any of which a game must belong to.
    pub exo: Vec<Vec<String>>,
    /// One entry per `-exo:` term: the eXo collections it names ([`tag_key`]),
    /// none of which a game may belong to.
    pub excluded_exo: Vec<Vec<String>>,
    /// One entry per `category:` term: the manual categories it names
    /// ([`tag_key`] of the name), any of which a game must be in.
    pub categories: Vec<Vec<String>>,
    /// One entry per `smart:` term: the smart categories it names, any of
    /// which a game must be in.
    pub smart: Vec<Vec<String>>,
    /// One entry per `collection:` term: matches either smart categories
    /// (collections) or legacy manual categories by name or prefix.
    pub collections: Vec<Vec<String>>,
    /// One entry per `-collection:` term: excludes games in any matching
    /// smart or manual category.
    pub excluded_collections: Vec<Vec<String>>,
}

/// The loose keys of a term's comma-separated names; `None` when it names
/// nothing, so the term stays text.
fn term_keys(rest: &str) -> Option<Vec<String>> {
    let keys: Vec<String> = rest
        .split(',')
        .map(tag_key)
        .filter(|k| !k.is_empty())
        .collect();
    (!keys.is_empty()).then_some(keys)
}

/// Whether `word` is an operator prefix with no value yet (`"tag:"`, `"-tag:"`,
/// `"mode:"`, `"category:"`, `"smart:"`, `"exo:"`, `"-exo:"`). Ignored while
/// typing or right after clicking an operator in the search help popover so the
/// library does not run a bogus text search for `"tag"`.
fn is_bare_operator(word: &str) -> bool {
    const OPS: &str = "tag:|-tag:|mode:|collection:|-collection:|category:|smart:|exo:|-exo:";
    OPS.split('|').any(|op| word.eq_ignore_ascii_case(op))
}

/// The rest of `word` after `prefix` (any case), if it starts with it.
fn after<'a>(word: &'a str, prefix: &str) -> Option<&'a str> {
    word.get(..prefix.len())
        .filter(|p| p.eq_ignore_ascii_case(prefix))
        .and_then(|_| word.get(prefix.len()..))
}

/// Which of `names` a term's `key` names: those whose loose key is `key`,
/// else those whose key starts with it.
fn named<'a, T: Clone>(key: &str, names: impl Iterator<Item = (&'a str, T)>) -> Vec<T> {
    let keyed: Vec<(String, T)> = names.map(|(n, v)| (tag_key(n), v)).collect();
    let whole: Vec<T> = keyed
        .iter()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .collect();
    if !whole.is_empty() {
        return whole;
    }
    keyed
        .into_iter()
        .filter(|(k, _)| k.starts_with(key))
        .map(|(_, v)| v)
        .collect()
}

/// How store tags compare: letters and digits only, lower case, so
/// `open-world` names "Open World".
pub fn tag_key(tag: &str) -> String {
    tag.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl ParsedQuery {
    /// Split `raw`. A `mode:` term (any case) names modes by their ids or
    /// usual spellings ([`GameMode::from_search`]), several separated by
    /// commas; a term naming something that isn't a mode stays text.
    pub fn new(raw: &str) -> Self {
        let mut text: Vec<&str> = Vec::new();
        let mut q = Self::default();
        for word in raw.split_whitespace() {
            if is_bare_operator(word) {
                continue;
            }
            let ops = [
                ("-collection:", &mut q.excluded_collections),
                ("collection:", &mut q.collections),
                ("category:", &mut q.categories),
                ("smart:", &mut q.smart),
                ("-tag:", &mut q.excluded_tags),
                ("tag:", &mut q.tags),
                ("-exo:", &mut q.excluded_exo),
                ("exo:", &mut q.exo),
            ];
            if ops.into_iter().any(|(prefix, dst)| {
                let Some(keys) = after(word, prefix).and_then(term_keys) else {
                    return false;
                };
                dst.push(keys);
                true
            }) {
                continue;
            }
            let named = after(word, "mode:").and_then(|rest| {
                let mut any = Vec::new();
                for part in rest.split(',').filter(|p| !p.is_empty()) {
                    any.extend(GameMode::from_search(part)?);
                }
                (!any.is_empty()).then(|| irori_core::game_mode::normalized(any))
            });
            match named {
                Some(any) => q.modes.push(any),
                None => text.push(word),
            }
        }
        q.text = text.join(" ");
        q
    }

    /// Resolve each `category:` term once against `user.categories` so filter
    /// loops test membership per game without recomputing `tag_key` or allocating.
    pub(crate) fn resolve_categories<'a>(
        &self,
        user: &'a crate::UserData,
    ) -> Vec<Vec<&'a std::collections::BTreeSet<String>>> {
        if self.categories.is_empty() {
            return Vec::new();
        }
        let keyed: Vec<(String, &std::collections::BTreeSet<String>)> = user
            .categories
            .iter()
            .map(|(n, games)| (tag_key(n), games))
            .collect();
        self.categories
            .iter()
            .map(|any| {
                let mut sets = Vec::new();
                for part in any {
                    let before = sets.len();
                    for (k, games) in &keyed {
                        if k == part {
                            sets.push(*games);
                        }
                    }
                    if sets.len() == before {
                        for (k, games) in &keyed {
                            if k.starts_with(part.as_str()) {
                                sets.push(*games);
                            }
                        }
                    }
                }
                sets
            })
            .collect()
    }

    /// Whether a game whose copies have `keys` passes every `category:`
    /// term of `user`'s manual categories.
    #[cfg(test)]
    pub(crate) fn categories_match(&self, user: &crate::UserData, keys: &[String]) -> bool {
        if self.categories.is_empty() {
            return true;
        }
        let resolved = self.resolve_categories(user);
        resolved.iter().all(|sets| {
            sets.iter()
                .any(|games| keys.iter().any(|k| games.contains(k)))
        })
    }

    /// The smart categories each `smart:` term names, by id: a game must be
    /// in one of each list. A term naming none has an empty list.
    pub fn smart_ids(&self, user: &crate::UserData) -> Vec<Vec<String>> {
        self.smart
            .iter()
            .map(|any| {
                named_dedup(any, || {
                    user.smart_categories
                        .iter()
                        .map(|(id, c)| (c.name.as_str(), id.clone()))
                })
            })
            .collect()
    }

    /// For each `collection:` term, returns `(smart_ids, manual_category_names)`
    /// matching any comma-separated part by exact name or prefix.
    pub fn collection_targets(&self, user: &crate::UserData) -> Vec<(Vec<String>, Vec<String>)> {
        resolve_collection_targets(&self.collections, user)
    }

    /// For each `-collection:` term, returns `(smart_ids, manual_category_names)`
    /// matching any comma-separated part by exact name or prefix.
    pub fn excluded_collection_targets(
        &self,
        user: &crate::UserData,
    ) -> Vec<(Vec<String>, Vec<String>)> {
        resolve_collection_targets(&self.excluded_collections, user)
    }

    /// Whether a game with `store_tags` passes every `tag:` and `-tag:` term.
    #[cfg(test)]
    pub(crate) fn tags_match<S: AsRef<str>>(&self, store_tags: &[S]) -> bool {
        self.tags_match_with_genres(store_tags, &[])
    }

    /// Whether a game with `store_tags` and `genres` passes every `tag:` and
    /// `-tag:` term. Keys match by prefix so typing `tag:rp` filters live as
    /// the user types.
    pub(crate) fn tags_match_with_genres<S: AsRef<str>>(
        &self,
        store_tags: &[S],
        genres: &[String],
    ) -> bool {
        if self.tags.is_empty() && self.excluded_tags.is_empty() {
            return true;
        }
        let any_matches = |wanted: &str| {
            store_tags
                .iter()
                .any(|t| tag_key_starts_with(t.as_ref(), wanted))
                || genres.iter().any(|g| tag_key_starts_with(g, wanted))
        };
        self.tags
            .iter()
            .all(|any| any.iter().any(|k| any_matches(k)))
            && self
                .excluded_tags
                .iter()
                .all(|any| !any.iter().any(|k| any_matches(k)))
    }

    /// Whether a game with `exo_collection` passes every `exo:` and `-exo:` term
    /// (prefix match so typing `exo:exod` narrows live).
    pub(crate) fn exo_match(&self, exo_collection: Option<&str>) -> bool {
        if self.exo.is_empty() && self.excluded_exo.is_empty() {
            return true;
        }
        let inc_ok = self.exo.iter().all(|any| {
            exo_collection
                .is_some_and(|raw| any.iter().any(|wanted| tag_key_starts_with(raw, wanted)))
        });
        let exc_ok = self.excluded_exo.iter().all(|any| {
            !exo_collection.is_some_and(|raw| {
                any.iter()
                    .any(|left_out| tag_key_starts_with(raw, left_out))
            })
        });
        inc_ok && exc_ok
    }

    /// Whether a game with `game_modes` passes every `mode:` term.
    pub(crate) fn modes_match(&self, game_modes: &[GameMode]) -> bool {
        self.modes
            .iter()
            .all(|any| any.iter().any(|m| game_modes.contains(m)))
    }
}

fn named_dedup<'a, I>(any: &[String], names: impl Fn() -> I) -> Vec<String>
where
    I: Iterator<Item = (&'a str, String)>,
{
    let mut ids: Vec<String> = any.iter().flat_map(|p| named(p, names())).collect();
    ids.sort();
    ids.dedup();
    ids
}

fn resolve_collection_targets(
    terms: &[Vec<String>],
    user: &crate::UserData,
) -> Vec<(Vec<String>, Vec<String>)> {
    terms
        .iter()
        .map(|any| {
            (
                named_dedup(any, || {
                    user.smart_categories
                        .iter()
                        .map(|(id, c)| (c.name.as_str(), id.clone()))
                }),
                named_dedup(any, || {
                    user.categories.keys().map(|n| (n.as_str(), n.clone()))
                }),
            )
        })
        .collect()
}

/// Folded search fields of every game of one library snapshot, in the
/// snapshot's order. Built once per revision ([`crate::LibrarySnapshot::search`]).
#[derive(Debug, Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
}

impl SearchIndex {
    pub fn build(games: &[Arc<GameInfo>]) -> Self {
        let entries = games
            .iter()
            .map(|g| {
                let alt_cap = g.alt_titles.len() + usize::from(g.folder_name.is_some());
                let mut alt = Vec::with_capacity(alt_cap);
                for t in &g.alt_titles {
                    if let Some(f) = FoldedField::new(t) {
                        alt.push(f);
                    }
                }
                if let Some(folder) = &g.folder_name
                    && let Some(f) = FoldedField::new(&split_camel(folder))
                {
                    alt.push(f);
                }
                let has_distinct_pub = g
                    .publisher
                    .as_deref()
                    .is_some_and(|p| g.developer.as_deref() != Some(p));
                let people_cap = usize::from(g.developer.is_some()) + usize::from(has_distinct_pub);
                let mut people = Vec::with_capacity(people_cap);
                if let Some(dev) = &g.developer
                    && let Some(f) = FoldedField::new(dev)
                {
                    people.push(f);
                }
                if has_distinct_pub
                    && let Some(pub_name) = &g.publisher
                    && let Some(f) = FoldedField::new(pub_name)
                {
                    people.push(f);
                }
                Entry {
                    title: FoldedField::new(&g.title),
                    alt: alt.into_boxed_slice(),
                    people: people.into_boxed_slice(),
                }
            })
            .collect();
        Self { entries }
    }

    /// Score the game at `ix` of the snapshot; `None` when it doesn't match.
    /// Higher is better.
    pub fn score(&self, ix: usize, query: &Query, game: &GameInfo) -> Option<i64> {
        let entry = self.entries.get(ix)?;
        let tier_score = |tier: MatchTier, typos: u32, person: bool| -> i64 {
            let base = match (tier, person) {
                (MatchTier::Exact, false) => 6000,
                (MatchTier::Prefix, false) => 5000,
                (MatchTier::Word, false) => 4000,
                (MatchTier::Fuzzy, false) => 2000,
                (MatchTier::Fuzzy, true) => 1000,
                (_, true) => 3000,
            };
            base - 100 * i64::from(typos)
        };
        let mut best: Option<i64> = None;
        if let Some((tier, typos)) = entry.title.as_ref().and_then(|f| f.matches(query)) {
            take(&mut best, tier_score(tier, typos, false));
        }
        for (fields, ceiling, fuzzy_cap, person, penalty) in [
            (&*entry.alt, 5800, 1800, false, 200),
            (&*entry.people, 3000, 1000, true, 0),
        ] {
            if best.is_some_and(|b| b >= ceiling) {
                continue;
            }
            for f in fields {
                if let Some((tier, typos)) =
                    f.matches_with(query, best.is_none_or(|b| b < fuzzy_cap))
                {
                    take(&mut best, tier_score(tier, typos, person) - penalty);
                    if best.is_some_and(|b| b >= ceiling) {
                        break;
                    }
                }
            }
        }
        // Letters in order ("wtchr"), for the title only and below every
        // word match. Gate the ASCII subsequence pre-filter strictly on both
        // strings being ASCII so SkimMatcherV2 handles all Unicode directly.
        if best.is_none_or(|b| b < 1500)
            && query.text.len() >= 3
            && (!query.is_ascii
                || !game.title.is_ascii()
                || is_ascii_subseq_ci(game.title.as_bytes(), query.text.as_bytes()))
            && let Some(s) = SKIM.with(|m| m.fuzzy_match(&game.title, &query.text))
            && s >= 2 * query.text.len() as i64
        {
            take(&mut best, 1000 + s.min(400));
        }
        best
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Keep the higher of two scores.
fn take(best: &mut Option<i64>, score: i64) {
    *best = Some(best.map_or(score, |b| b.max(score)));
}

thread_local! {
    static SKIM: SkimMatcherV2 = SkimMatcherV2::default();
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
