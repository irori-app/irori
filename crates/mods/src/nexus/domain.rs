//! Word-level game title normalization and Nexus Mods domain matching.
//!
//! Used by [`super::resolve_game_domain`] and [`crate::gamebanana`] so Roman
//! numerals, ampersands, punctuation, and storefront edition suffixes match
//! accurately without cross-linking different games in the same franchise or
//! matching unrelated titles on bare edition words like `"Complete"`.

use serde_json::Value;

use super::is_domain;

/// Edition suffixes commonly appended by storefronts (Steam, Epic, GOG) that
/// mod sites omit from their canonical game title. Ordered longest-first so
/// compound labels strip cleanly before bare words.
const EDITION_SUFFIXES: &[&str] = &[
    "game of the year edition",
    "game of the year",
    "the complete edition",
    "complete edition",
    "complete collection",
    "definitive edition",
    "enhanced edition",
    "goty edition",
    "director's cut",
    "directors cut",
    "windows edition",
    "special edition",
    "anniversary edition",
    "deluxe edition",
    "ultimate edition",
    "royal edition",
    "gold edition",
    "standard edition",
    "hd edition",
    "intergrade",
    "complete",
    "enhanced",
    "goty",
    "remastered",
    "gold",
];

/// Folded word sequences corresponding to [`EDITION_SUFFIXES`], longest-first.
const FOLDED_EDITION_TAILS: &[&[&str]] = &[
    &["game", "of", "the", "year", "edition"],
    &["game", "of", "the", "year"],
    &["the", "complete", "edition"],
    &["complete", "edition"],
    &["complete", "collection"],
    &["definitive", "edition"],
    &["enhanced", "edition"],
    &["goty", "edition"],
    &["directors", "cut"],
    &["windows", "edition"],
    &["special", "edition"],
    &["anniversary", "edition"],
    &["deluxe", "edition"],
    &["ultimate", "edition"],
    &["royal", "edition"],
    &["gold", "edition"],
    &["standard", "edition"],
    &["hd", "edition"],
    &["intergrade"],
    &["complete"],
    &["enhanced"],
    &["goty"],
    &["remastered"],
    &["gold"],
];

pub(crate) fn roman_to_arabic(word: &str) -> Option<&'static str> {
    match word {
        "ii" => Some("2"),
        "iii" => Some("3"),
        "iv" => Some("4"),
        "v" => Some("5"),
        "vi" => Some("6"),
        "vii" => Some("7"),
        "viii" => Some("8"),
        "ix" => Some("9"),
        "x" => Some("10"),
        "xi" => Some("11"),
        "xii" => Some("12"),
        "xiii" => Some("13"),
        "xiv" => Some("14"),
        "xv" => Some("15"),
        "xvi" => Some("16"),
        _ => None,
    }
}

fn arabic_to_roman(word: &str) -> Option<&'static str> {
    match word {
        "2" => Some("II"),
        "3" => Some("III"),
        "4" => Some("IV"),
        "5" => Some("V"),
        "6" => Some("VI"),
        "7" => Some("VII"),
        "8" => Some("VIII"),
        "9" => Some("IX"),
        "10" => Some("X"),
        "11" => Some("XI"),
        "12" => Some("XII"),
        "13" => Some("XIII"),
        "14" => Some("XIV"),
        "15" => Some("XV"),
        "16" => Some("XVI"),
        _ => None,
    }
}

/// Normalize a game title into lowercase word tokens: `&` -> `"and"`, strip
/// trademark symbols and apostrophes, split on non-alphanumerics, and map
/// Roman numerals `II`–`XVI` to Arabic digits (leaving `"I"` untouched).
pub(crate) fn fold_title_words(title: &str) -> Vec<String> {
    let cleaned = title
        .replace('&', " and ")
        .replace(['™', '®', '©', '\'', '’', '`'], "");
    cleaned
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let lower = w.to_lowercase();
            roman_to_arabic(&lower).map(str::to_owned).unwrap_or(lower)
        })
        .collect()
}

/// All numeric installment tokens in a folded word list.
pub(crate) fn installment_numbers(words: &[String]) -> Vec<&str> {
    words
        .iter()
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
        .map(String::as_str)
        .collect()
}

/// Strip trailing storefront edition words from a folded title without ever
/// emptying the title.
pub(crate) fn strip_trailing_edition(mut words: &[String]) -> &[String] {
    loop {
        let mut stripped = false;
        for tail in FOLDED_EDITION_TAILS {
            if words.len() > tail.len()
                && words
                    .get(words.len() - tail.len()..)
                    .is_some_and(|s| s.iter().map(String::as_str).eq(tail.iter().copied()))
                && let Some(prefix) = words.get(..words.len() - tail.len())
            {
                words = prefix;
                stripped = true;
                break;
            }
        }
        if !stripped {
            return words;
        }
    }
}

/// Whether `words` consists exclusively of storefront edition labels (such as
/// `"Complete"`, `"The Complete Edition"`, or `"Game of the Year Edition"`).
pub(crate) fn is_edition_only(words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let mut rem = words;
    while !rem.is_empty() {
        let mut matched = false;
        for tail in FOLDED_EDITION_TAILS {
            if rem.len() >= tail.len()
                && rem
                    .get(..tail.len())
                    .is_some_and(|s| s.iter().map(String::as_str).eq(tail.iter().copied()))
                && let Some(rest) = rem.get(tail.len()..)
            {
                rem = rest;
                matched = true;
                break;
            }
        }
        if !matched {
            return false;
        }
    }
    true
}

/// Words marking companion content or DLC rather than the base game.
pub(crate) fn has_addon_word(words: &[String]) -> bool {
    words.iter().any(|w| {
        matches!(
            w.as_str(),
            "soundtrack"
                | "ost"
                | "dlc"
                | "pack"
                | "bundle"
                | "demo"
                | "toolkit"
                | "bonus"
                | "skin"
                | "skins"
                | "expansion"
                | "season"
                | "artbook"
                | "costume"
                | "pass"
                | "beta"
                | "playtest"
        )
    })
}

fn strip_one_edition_suffix(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for suffix in EDITION_SUFFIXES {
        let Some(rest) = lower.strip_suffix(suffix) else {
            continue;
        };
        if rest.chars().last().is_none_or(char::is_alphanumeric) {
            continue;
        }
        let trimmed = rest
            .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—'));
        if trimmed.len() >= 3
            && let Some(prefix) = text.get(..trimmed.len())
        {
            let candidate = prefix.trim().to_string();
            if !candidate.is_empty() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Clean trademark symbols and produce canonical search candidates (full clean
/// title, plus edition-stripped title when an edition suffix is present).
pub(crate) fn title_candidates(title: &str) -> Vec<String> {
    let cleaned: String = title
        .chars()
        .filter(|&c| !matches!(c, '™' | '®' | '©'))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Vec::new();
    }
    let mut out = vec![cleaned.clone()];
    let mut cur = cleaned;
    while let Some(candidate) = strip_one_edition_suffix(&cur) {
        if out.iter().any(|x| x.eq_ignore_ascii_case(&candidate)) {
            break;
        }
        cur = candidate.clone();
        out.push(candidate);
    }
    out
}

/// Split off a multi-word possessive creator prefix (e.g. `"Sid Meier's Civilization VI"`
/// -> `"Civilization VI"`), requiring `>= 2` words on both sides so titles like
/// `"Baldur's Gate 3"` or `"No Man's Sky"` are never truncated.
fn after_possessive_creator(title: &str) -> Option<&str> {
    for sep in ["'s ", "’s "] {
        let Some((prefix, rest)) = title.split_once(sep) else {
            continue;
        };
        let rest = rest.trim();
        let prefix_words = fold_title_words(prefix);
        let rest_words = fold_title_words(rest);
        if prefix_words.len() >= 2 && rest_words.len() >= 2 && !is_edition_only(&rest_words) {
            return Some(rest);
        }
    }
    None
}

/// Split off a valid post-`:` subtitle (e.g. `"The Elder Scrolls V: Skyrim Special Edition"`
/// -> `"Skyrim Special Edition"`), rejecting pure edition suffixes like `"Complete"`.
fn after_series_colon(title: &str) -> Option<&str> {
    let (_, rest) = title.split_once(':')?;
    let rest = rest.trim();
    if rest.len() < 5 {
        return None;
    }
    let words = fold_title_words(rest);
    (!is_edition_only(&words)).then_some(rest)
}

/// Split off a numbered pre-`:` base title (e.g. `"The Witcher 3: Wild Hunt"` ->
/// `"The Witcher 3"`), rejecting unnumbered franchises like `"Fallout: New Vegas"`.
fn numbered_before_colon(title: &str) -> Option<&str> {
    let (prefix, rest) = title.split_once(':')?;
    let prefix = prefix.trim();
    let prefix_words = fold_title_words(prefix);
    let rest_words = fold_title_words(rest);
    if !installment_numbers(&prefix_words).is_empty()
        && !rest_words.is_empty()
        && !has_addon_word(&rest_words)
    {
        Some(prefix)
    } else {
        None
    }
}

/// Swap Roman <-> Arabic installment tokens in a display title for GraphQL `WILDCARD` lookup.
fn toggle_numeral_style(title: &str) -> Option<String> {
    let mut changed = false;
    let tokens: Vec<String> = title
        .split_whitespace()
        .map(|tok| {
            let trimmed = tok.trim_matches(|c: char| !c.is_alphanumeric());
            if trimmed.is_empty() {
                return tok.to_string();
            }
            let lower = trimmed.to_ascii_lowercase();
            let replacement = roman_to_arabic(&lower).or_else(|| arabic_to_roman(&lower));
            match replacement {
                Some(rep) if !rep.eq_ignore_ascii_case(trimmed) => {
                    changed = true;
                    tok.replacen(trimmed, rep, 1)
                }
                _ => tok.to_string(),
            }
        })
        .collect();
    changed.then(|| tokens.join(" "))
}

/// Swap `"and"` <-> `"&"` in a display title for GraphQL `WILDCARD` lookup.
fn toggle_ampersand(title: &str) -> Option<String> {
    if title.contains('&') {
        let out = title
            .replace('&', " and ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return (out != title).then_some(out);
    }
    let mut changed = false;
    let tokens: Vec<&str> = title
        .split_whitespace()
        .map(|tok| {
            if tok.eq_ignore_ascii_case("and") {
                changed = true;
                "&"
            } else {
                tok
            }
        })
        .collect();
    changed.then(|| tokens.join(" "))
}

/// Score a single Nexus Mods game node against `target_title` using strict
/// word-level normalization and installment-number preservation.
fn score_game_node(target_title: &str, node_name: &str, domain: &str) -> Option<u32> {
    let target_words = fold_title_words(target_title);
    let node_words = fold_title_words(node_name);
    if target_words.is_empty() || node_words.is_empty() {
        return None;
    }
    let target_joined = target_words.concat();
    if node_words == target_words || domain == target_joined {
        return Some(400);
    }

    let target_base = strip_trailing_edition(&target_words);
    let node_base = strip_trailing_edition(&node_words);
    let target_nums = installment_numbers(target_base);
    let node_nums = installment_numbers(node_base);

    // Numbered pre-colon match ("The Witcher 3: Wild Hunt" -> "The Witcher 3")
    // outranks generic post-colon subtitle matches when both are present.
    if !target_nums.is_empty()
        && target_nums == node_nums
        && let Some(before) = numbered_before_colon(target_title)
        && fold_title_words(before) == node_base
    {
        return Some(360);
    }

    let target_after_colon = after_series_colon(target_title).map(fold_title_words);
    let target_after_possessive = after_possessive_creator(target_title).map(fold_title_words);
    if target_after_colon.as_deref() == Some(node_words.as_slice())
        || target_after_possessive.as_deref() == Some(node_words.as_slice())
    {
        return Some(350);
    }

    if node_base == target_base || domain == target_base.concat() {
        return Some(300);
    }

    if let Some(after_words) = target_after_colon.as_deref() {
        let after_base = strip_trailing_edition(after_words);
        if node_base == after_base || domain == after_base.concat() {
            return Some(280);
        }
    }
    if let Some(poss_words) = target_after_possessive.as_deref() {
        let poss_base = strip_trailing_edition(poss_words);
        if node_base == poss_base || domain == poss_base.concat() {
            return Some(280);
        }
    }

    if !target_nums.is_empty()
        && target_nums == node_nums
        && let Some(node_before) = numbered_before_colon(node_name)
        && fold_title_words(node_before) == target_base
        && !has_addon_word(&node_words)
    {
        return Some(250);
    }

    None
}

/// Extract the best matching Nexus `domainName` from a GraphQL `games` answer.
pub(super) fn parse_game_domain(v: &Value, target_title: &str) -> Option<String> {
    let nodes = v.pointer("/data/games/nodes").and_then(Value::as_array)?;
    let mut best: Option<(u32, String)> = None;
    for node in nodes {
        let Some(domain) = node
            .get("domainName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| is_domain(d))
        else {
            continue;
        };
        let name = node.get("name").and_then(Value::as_str).unwrap_or(domain);
        let Some(score) = score_game_node(target_title, name, domain) else {
            continue;
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, domain.to_string()));
        }
    }
    best.map(|(_, d)| d)
}

/// Name variants to look up a store title on Nexus Mods, best match first.
pub(super) fn domain_candidates(title: &str) -> Vec<String> {
    const MAX_CANDIDATES: usize = 6;
    let base_cands = title_candidates(title);
    let Some(cleaned) = base_cands.first().cloned() else {
        return Vec::new();
    };
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |cand: String| {
        let trimmed = cand.trim();
        if !trimmed.is_empty()
            && candidates.len() < MAX_CANDIDATES
            && !candidates.iter().any(|c| c.eq_ignore_ascii_case(trimmed))
        {
            candidates.push(trimmed.to_string());
        }
    };

    push(cleaned.clone());
    let primary_base = base_cands.last().unwrap_or(&cleaned);
    // Punctuation-free colon variant (e.g. "Fallout: New Vegas" -> "Fallout New Vegas").
    if primary_base.contains(':') {
        let no_colon = primary_base
            .replace(':', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        push(no_colon);
    }
    // Numbered pre-colon base (e.g. "The Witcher 3: Wild Hunt" -> "The Witcher 3").
    if let Some(prefix) = numbered_before_colon(primary_base) {
        push(prefix.to_string());
    }
    // Series/creator prefixes dropped by Nexus ("The Elder Scrolls V: Skyrim Special Edition"
    // -> "Skyrim Special Edition") run before edition stripping so Special Edition beats base.
    if let Some(rest) = after_series_colon(&cleaned) {
        push(rest.to_string());
    }
    if let Some(rest) = after_possessive_creator(&cleaned) {
        push(rest.to_string());
        if let Some(swapped) = toggle_numeral_style(rest) {
            push(swapped);
        }
    }
    if cleaned.contains('-') {
        push(cleaned.replace('-', " "));
    }
    // Edition-stripped base titles (e.g. "Heroes of Might and Magic 4: Complete" -> "... 4").
    for stripped in base_cands.iter().skip(1) {
        push(stripped.clone());
        if let Some(rest) = after_series_colon(stripped) {
            push(rest.to_string());
        }
    }
    // Bounded Roman <-> Arabic and "and" <-> "&" variants for GraphQL WILDCARD lookup.
    let lookup_root = numbered_before_colon(primary_base)
        .unwrap_or(primary_base)
        .to_string();
    let swapped_num = toggle_numeral_style(&lookup_root);
    if let Some(ref s) = swapped_num {
        push(s.clone());
    }
    if let Some(amp) = toggle_ampersand(&lookup_root) {
        push(amp);
    }
    if let Some(ref s) = swapped_num
        && let Some(amp) = toggle_ampersand(s)
    {
        push(amp);
    }
    candidates
}
