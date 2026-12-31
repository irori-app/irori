//! Offline compatibility matching for `cnc-ddraw` (`FunkyFr3sh/cnc-ddraw`),
//! scoped to classic Windows DirectDraw games from 1990-2003, plus shared
//! `ddraw` override detection helpers for Settings UI.

use std::sync::LazyLock;

use irori_core::{DllOverride, GameInfo, InstallPlatform, Runner, text::fold_char};
use serde_json::Value;

const CNC_DDRAW_MIN_YEAR: i32 = 1990;
const CNC_DDRAW_MAX_YEAR: i32 = 2003;

const SUPPORTED_TITLES_RAW: &str = include_str!("cnc_ddraw_titles.txt");

static SUPPORTED_TITLES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    SUPPORTED_TITLES_RAW
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
});

/// Tokens marking modern remasters, remakes, or companion add-ons that must
/// never match the 1990-2003 DirectDraw catalog (even when a game lacks a
/// release date).
const EXCLUDED_WORDS: &[&str] = &[
    "anniversary",
    "artbook",
    "beta",
    "definitive",
    "demo",
    "dlc",
    "enhanced",
    "hd",
    "ost",
    "playtest",
    "reforged",
    "remake",
    "remaster",
    "remastered",
    "resurrected",
    "sdk",
    "soundtrack",
    "toolkit",
    "vr",
];

/// Trailing classic retail edition suffixes stripped after a verbatim miss so
/// titles like `"Heroes of Might and Magic III: Complete"` or
/// `"Command & Conquer Gold"` match their canonical catalog entry.
const CLASSIC_EDITION_SUFFIXES: &[&str] = &[
    " game of the year edition",
    " game of the year",
    " goty",
    " gold edition",
    " gold",
    " complete edition",
    " complete",
    " deluxe edition",
    " deluxe",
    " platinum edition",
    " platinum",
    " special edition",
    " the original saga",
    " original saga",
];

fn parse_release_year(date: &str) -> Option<i32> {
    date.trim().get(..4)?.parse::<i32>().ok()
}

fn is_windows_pc_game(game: &GameInfo) -> bool {
    if game.is_dlc
        || *game.runner_ref() == Runner::Emulation
        || game.browser_url.is_some()
        || game.flatpak_app_id.is_some()
    {
        return false;
    }
    if let Some(installed) = game.installed_platform() {
        return installed == InstallPlatform::Windows;
    }
    if !game.platforms.is_empty() {
        return game.platforms.contains(&InstallPlatform::Windows);
    }
    !game.is_linux_native && !game.is_mac_native
}

fn fold_roman_word(word: &str, index: usize) -> Option<&'static str> {
    match word {
        "ii" => Some("2"),
        "iii" => Some("3"),
        "iv" => Some("4"),
        "v" if index > 0 => Some("5"),
        "vi" => Some("6"),
        "vii" => Some("7"),
        "viii" => Some("8"),
        "ix" => Some("9"),
        "x" if index > 0 => Some("10"),
        "xi" => Some("11"),
        "xii" => Some("12"),
        "xiii" => Some("13"),
        _ => None,
    }
}

fn normalize_words(raw: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, words: &mut Vec<String>| {
        if cur.is_empty() {
            return;
        }
        let idx = words.len();
        if let Some(digit) = fold_roman_word(cur, idx) {
            cur.clear();
            cur.push_str(digit);
        }
        words.push(std::mem::take(cur));
    };
    for c in raw.chars() {
        if c == '&' {
            flush(&mut cur, &mut words);
            words.push(String::from("and"));
        } else if matches!(c, '\'' | '’' | '`') {
            // Join contractions/possessives ("Baldur's" -> "baldurs").
        } else {
            fold_char(c, |f| {
                if f.is_alphanumeric() {
                    cur.push(f);
                } else {
                    flush(&mut cur, &mut words);
                }
            });
        }
    }
    flush(&mut cur, &mut words);
    words
}

fn lookup_exact(candidate: &str) -> bool {
    let titles = &*SUPPORTED_TITLES;
    if titles.binary_search(&candidate).is_ok() {
        return true;
    }
    candidate
        .strip_prefix("the ")
        .is_some_and(|bare| titles.binary_search(&bare).is_ok())
}

fn lookup_with_classic_suffix(candidate: &str) -> bool {
    if lookup_exact(candidate) {
        return true;
    }
    CLASSIC_EDITION_SUFFIXES.iter().any(|suffix| {
        candidate
            .strip_suffix(suffix)
            .is_some_and(|base| !base.is_empty() && lookup_exact(base))
    })
}

fn matches_supported_title(raw: &str) -> bool {
    let words = normalize_words(raw);
    if words.is_empty() || words.iter().any(|w| EXCLUDED_WORDS.contains(&w.as_str())) {
        return false;
    }
    let joined = words.join(" ");
    if lookup_with_classic_suffix(&joined) {
        return true;
    }
    if let Some(rest) = joined.strip_prefix("c and c ") {
        let expanded = format!("command and conquer {rest}");
        if lookup_with_classic_suffix(&expanded) {
            return true;
        }
    }
    false
}

/// Whether `game` is a classic Windows DirectDraw game (1990-2003) on the
/// curated `cnc-ddraw` compatibility list.
///
/// `release_year` should come from the enriched library snapshot when
/// available so post-2003 remasters and reboots are rejected cleanly.
pub fn is_supported_game(game: &GameInfo, release_year: Option<i32>) -> bool {
    if !is_windows_pc_game(game) {
        return false;
    }
    if let Some(year) = release_year
        && !(CNC_DDRAW_MIN_YEAR..=CNC_DDRAW_MAX_YEAR).contains(&year)
    {
        return false;
    }
    std::iter::once(game.title.as_str())
        .chain(game.alt_titles.iter().map(String::as_str))
        .any(matches_supported_title)
}

/// Convenience wrapper for materialized [`GameInfo`] records whose own
/// `release_date` field already carries any enriched date.
pub fn is_supported_game_info(game: &GameInfo) -> bool {
    let year = game.release_date.as_deref().and_then(parse_release_year);
    is_supported_game(game, year)
}

/// Which setting currently determines the effective `ddraw` DLL override when
/// `cnc-ddraw` is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdrawOverrideSource {
    /// Explicit entry in `iroriDllOverrides` with its normalized Wine mode.
    DllOverrides(String),
    /// Explicit `ddraw=` entry inside a `WINEDLLOVERRIDES` environment variable.
    WineDllOverridesEnv,
    /// Managed default (`ddraw=n,b`) supplied by Irori.
    Default,
}

/// Inspect raw `iroriDllOverrides` and `enviromentOptions` JSON fields to report
/// which `ddraw` override takes precedence without leaking unrelated values.
pub fn detect_ddraw_override_in_json(
    dll_overrides: Option<&Value>,
    env_options: Option<&Value>,
    has_ddraw: impl Fn(&str) -> bool,
) -> DdrawOverrideSource {
    if let Some((_, mode)) = dll_overrides
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rev()
        .filter_map(|entry| {
            DllOverride::new(entry.get("dll")?.as_str()?, entry.get("mode")?.as_str()?)?.wine_pair()
        })
        .find(|(dll, _)| has_ddraw(dll))
    {
        return DdrawOverrideSource::DllOverrides(mode.to_string());
    }
    if env_options
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rfind(|v| {
            v.get("key")
                .and_then(Value::as_str)
                .is_some_and(|key| key.trim().eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        })
        .and_then(|v| v.get("value")?.as_str())
        .is_some_and(has_ddraw)
    {
        return DdrawOverrideSource::WineDllOverridesEnv;
    }
    DdrawOverrideSource::Default
}

#[cfg(test)]
#[path = "cnc_ddraw_compat_tests.rs"]
mod tests;
