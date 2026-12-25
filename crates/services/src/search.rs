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

use std::sync::Arc;

use fuzzy_matcher::FuzzyMatcher as _;
use fuzzy_matcher::skim::SkimMatcherV2;
use irori_core::{GameInfo, GameMode};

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

/// One searchable text, folded (lower case, accents dropped, Roman numerals
/// also read as digits, and title initials computed).
#[derive(Debug, Clone, Default)]
pub struct FoldedField {
    /// Folded text, words separated by one space.
    text: String,
    /// Byte offset into `text` past a leading English article, or 0.
    bare_offset: usize,
    /// The text with Roman numerals read as digits, when different from `text`.
    digits: Option<String>,
    /// Each word's `(start, end)` byte range in `text`, with its other spelling
    /// (Roman numeral ↔ digits).
    words: Vec<(u32, u32, Option<&'static str>)>,
    /// First letter of each word, numbers kept whole ("rdr2").
    initials: String,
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
            .find_map(|a| text.starts_with(a).then_some(a.len()))
            .unwrap_or(0);
        let mut words = Vec::new();
        let mut initials = String::with_capacity(16);
        let mut digits: Option<String> = None;
        let mut offset = 0usize;
        for (ix, w) in text.split(' ').enumerate() {
            let end = offset + w.len();
            let alt = other_spelling(w, ix);
            let roman_digit = alt.filter(|a| a.bytes().all(|b| b.is_ascii_digit()));
            if let Some(out) = digits.as_mut() {
                out.push(' ');
                out.push_str(roman_digit.unwrap_or(w));
            } else if let Some(d) = roman_digit {
                let mut s = String::with_capacity(text.len());
                s.push_str(text.get(..offset).unwrap_or(""));
                s.push_str(d);
                digits = Some(s);
            }
            if !matches!(w, "the" | "a" | "an" | "of" | "and") {
                if w.bytes().all(|b| b.is_ascii_digit()) {
                    initials.push_str(w);
                } else if let Some(d) = alt {
                    initials.push_str(d);
                } else if let Some(c) = w.chars().next() {
                    initials.push(c);
                }
            }
            if let (Ok(s), Ok(e)) = (u32::try_from(offset), u32::try_from(end)) {
                words.push((s, e, alt));
            }
            offset = end + 1;
        }
        Some(Self {
            text,
            bare_offset,
            digits,
            words,
            initials,
        })
    }

    /// The folded text.
    pub fn text(&self) -> &str {
        &self.text
    }

    fn word_str(&self, start: u32, end: u32) -> &str {
        self.text.get(start as usize..end as usize).unwrap_or("")
    }

    /// The best tier `query` reaches here, with the typos it took.
    pub fn matches(&self, query: &Query) -> Option<(MatchTier, u32)> {
        self.matches_with(query, true)
    }

    fn matches_with(&self, query: &Query, allow_fuzzy: bool) -> Option<(MatchTier, u32)> {
        let bare = self.text.get(self.bare_offset..).unwrap_or(&self.text);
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
                .any(|&(s, e, alt)| self.word_str(s, e).starts_with(q) || alt == Some(q))
        };
        if query.words.iter().all(|q| word_start(q))
            || (query.words.len() == 1
                && query.text.len() >= 2
                && self.words.len() > 1
                && self.initials.starts_with(&query.text))
        {
            return Some((MatchTier::Word, 0));
        }
        if !allow_fuzzy {
            return None;
        }
        let mut typos = 0;
        for q in &query.words {
            let allowed = allowed_typos(q);
            if allowed == 0 {
                return None;
            }
            typos += self
                .words
                .iter()
                .filter_map(|&(s, e, _)| word_distance(q, self.word_str(s, e), allowed))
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
    alt: Vec<FoldedField>,
    /// Developer and publisher.
    people: Vec<FoldedField>,
}

/// A folded query, ready to score many games.
#[derive(Debug, Clone)]
pub struct Query {
    text: String,
    /// The text with Roman numerals read as digits.
    digits: String,
    has_digits: bool,
    words: Vec<String>,
}

impl Query {
    /// Fold `raw`; `None` when nothing searchable is left.
    pub fn new(raw: &str) -> Option<Self> {
        let text = fold(raw);
        if text.is_empty() {
            return None;
        }
        let words: Vec<String> = text.split(' ').map(str::to_string).collect();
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
            words,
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

    /// Whether a game whose copies have `keys` passes every `category:`
    /// term of `user`'s manual categories.
    pub(crate) fn categories_match(&self, user: &crate::UserData, keys: &[String]) -> bool {
        self.categories.iter().all(|any| {
            any.iter().any(|part| {
                named(
                    part,
                    user.categories.iter().map(|(n, games)| (n.as_str(), games)),
                )
                .iter()
                .any(|games| keys.iter().any(|k| games.contains(k)))
            })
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
        let keys: Vec<String> = store_tags
            .iter()
            .map(|t| tag_key(t.as_ref()))
            .chain(genres.iter().map(|g| tag_key(g)))
            .collect();
        self.tags
            .iter()
            .all(|any| any.iter().any(|k| keys.iter().any(|t| t.starts_with(k))))
            && self
                .excluded_tags
                .iter()
                .all(|any| !any.iter().any(|k| keys.iter().any(|t| t.starts_with(k))))
    }

    /// Whether a game with `exo_collection` passes every `exo:` and `-exo:` term
    /// (prefix match so typing `exo:exod` narrows live).
    pub(crate) fn exo_match(&self, exo_collection: Option<&str>) -> bool {
        if self.exo.is_empty() && self.excluded_exo.is_empty() {
            return true;
        }
        let key = exo_collection.map(tag_key);
        let inc_ok = self.exo.iter().all(|any| {
            key.as_ref()
                .is_some_and(|k| any.iter().any(|wanted| k.starts_with(wanted)))
        });
        let exc_ok = self.excluded_exo.iter().all(|any| {
            !key.as_ref()
                .is_some_and(|k| any.iter().any(|left_out| k.starts_with(left_out)))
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
                let mut alt: Vec<FoldedField> = g
                    .alt_titles
                    .iter()
                    .filter_map(|t| FoldedField::new(t))
                    .collect();
                if let Some(folder) = &g.folder_name {
                    alt.extend(FoldedField::new(&split_camel(folder)));
                }
                Entry {
                    title: FoldedField::new(&g.title),
                    alt,
                    people: [&g.developer, &g.publisher]
                        .into_iter()
                        .flatten()
                        .filter_map(|p| FoldedField::new(p))
                        .collect(),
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
            (&entry.alt, 5800, 1800, false, 200),
            (&entry.people, 3000, 1000, true, 0),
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
        // word match.
        if best.is_none_or(|b| b < 1500)
            && query.text.len() >= 3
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

/// Typos a query word may hold: none for short words (they are prefixes
/// while typing), one from four letters, two from eight.
fn allowed_typos(word: &str) -> u32 {
    match word.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Typos between query word `q` and field word `w`, comparing against the
/// whole word and against its start (a word still being typed), when within
/// `allowed`.
fn word_distance(q: &str, w: &str, allowed: u32) -> Option<u32> {
    if q.is_ascii() && w.is_ascii() {
        return word_distance_slice(q.as_bytes(), w.as_bytes(), allowed);
    }
    let fill = |s: &str, buf: &mut [char; 64]| -> Option<usize> {
        let mut n = 0;
        for c in s.chars() {
            *buf.get_mut(n)? = c;
            n += 1;
        }
        Some(n)
    };
    let (mut qb, mut wb) = (['\0'; 64], ['\0'; 64]);
    if let (Some(ql), Some(wl)) = (fill(q, &mut qb), fill(w, &mut wb)) {
        return word_distance_slice(qb.get(..ql)?, wb.get(..wl)?, allowed);
    }
    let (qv, wv): (Vec<char>, Vec<char>) = (q.chars().collect(), w.chars().collect());
    word_distance_slice(&qv, &wv, allowed)
}

fn word_distance_slice<T: PartialEq>(q: &[T], w: &[T], allowed: u32) -> Option<u32> {
    let mut best: Option<u32> = None;
    let lens = [w.len(), q.len(), q.len() + 1, q.len().saturating_sub(1)];
    for (idx, &len) in lens.iter().enumerate() {
        let cap = best.map_or(allowed, |b| b.saturating_sub(1));
        if lens.get(..idx).is_some_and(|p| p.contains(&len))
            || len == 0
            || len > w.len()
            || (len != w.len() && len < 4)
            || q.len().abs_diff(len) as u32 > cap
        {
            continue;
        }
        if let Some(d) = w.get(..len).and_then(|p| osa_bounded(q, p, cap)) {
            best = Some(d);
            if d == 0 {
                break;
            }
        }
    }
    best
}

/// Optimal string alignment distance capped at `allowed` (`None` if exceeded).
fn osa_bounded<T: PartialEq>(a: &[T], b: &[T], allowed: u32) -> Option<u32> {
    let m = b.len();
    if a.len().abs_diff(m) as u32 > allowed {
        return None;
    }
    let (mut s0, mut s1, mut s2) = ([0u32; 64], [0u32; 64], [0u32; 64]);
    let mut heap = (m >= 64).then(|| vec![0u32; (m + 1) * 3]);
    let (mut prev2, mut prev, mut cur): (&mut [u32], &mut [u32], &mut [u32]) = match heap.as_mut() {
        Some(v) => {
            let mut chunks = v.chunks_exact_mut(m + 1);
            (chunks.next()?, chunks.next()?, chunks.next()?)
        }
        None => (&mut s0, &mut s1, &mut s2),
    };
    prev.iter_mut()
        .take(m + 1)
        .enumerate()
        .for_each(|(j, s)| *s = j as u32);
    for (i0, ai) in a.iter().enumerate() {
        let i = (i0 + 1) as u32;
        if let Some(c0) = cur.first_mut() {
            *c0 = i;
        }
        let (mut row_min, mut prev_cur, mut prev_diag) = (i, i, i0 as u32);
        let a_prev = i0.checked_sub(1).and_then(|k| a.get(k));
        let mut b_prev: Option<(usize, &T)> = None;
        for (j0, bj) in b.iter().enumerate() {
            let j = j0 + 1;
            let prev_j = prev.get(j).copied().unwrap_or(u32::MAX / 2);
            let mut v = (prev_j + 1)
                .min(prev_cur + 1)
                .min(prev_diag + u32::from(ai != bj));
            if let (Some(ap), Some((pj, bp))) = (a_prev, b_prev)
                && ai == bp
                && ap == bj
                && let Some(&p2) = prev2.get(pj)
            {
                v = v.min(p2 + 1);
            }
            if let Some(slot) = cur.get_mut(j) {
                *slot = v;
            }
            row_min = row_min.min(v);
            (prev_cur, prev_diag, b_prev) = (v, prev_j, Some((j0, bj)));
        }
        if row_min > allowed {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev.get(m).copied().filter(|&d| d <= allowed)
}

/// Lower case, accents dropped, `&` read as "and", everything else that is
/// not a letter or digit a word break; words separated by one space.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    let mut push = |c: char, out: &mut String| {
        if c == ' ' {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(c);
            space = false;
        }
    };
    for c in s.chars() {
        if c == '&' {
            " and ".chars().for_each(|c| push(c, &mut out));
        } else if !matches!(c, '\'' | '’' | '`') {
            irori_core::text::fold_char(c, |f| {
                push(if f.is_alphanumeric() { f } else { ' ' }, &mut out)
            });
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The other spelling of a sequel number: digits for a Roman numeral and
/// the numeral for digits, from 2 to 20. "I", and a lone "V" or "X" as the
/// first word, are words rather than numbers.
fn other_spelling(word: &str, position: usize) -> Option<&'static str> {
    const ROMAN: [&str; 21] = [
        "", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii",
        "xiv", "xv", "xvi", "xvii", "xviii", "xix", "xx",
    ];
    const DIGITS: [&str; 21] = [
        "", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        "17", "18", "19", "20",
    ];
    if let Ok(n) = word.parse::<usize>() {
        return ROMAN.get(n).copied().filter(|_| n >= 2);
    }
    let n = ROMAN.iter().position(|r| *r == word)?;
    if n < 2 || (word.len() == 1 && position == 0) {
        return None;
    }
    DIGITS.get(n).copied()
}

/// "TheWitcher3" → "The Witcher 3", for folder names.
fn split_camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if prev.is_some_and(|p| {
            (p.is_lowercase() && c.is_uppercase())
                || (p.is_alphabetic() && c.is_ascii_digit())
                || (p.is_ascii_digit() && c.is_alphabetic())
        }) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
