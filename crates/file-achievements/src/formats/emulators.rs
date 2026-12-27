//! Parsers for the section, hex, line and inline formats Steam API emulators
//! use. Text only; the caller reads the file.

use super::{LocalUnlock, Unlocks, get, ini, merge, progress, truthy};

const ACHIEVED_KEYS: [&str; 5] = ["achieved", "unlocked", "earned", "unlock", "haveachieved"];
const TIME_KEYS: [&str; 7] = [
    "unlocktime",
    "unlock_time",
    "timeunlocked",
    "earned_time",
    "timestamp",
    "time",
    "haveachievedtime",
];

/// Seconds from a text field, 0 when missing or invalid. Some emulators
/// write a 7-digit value scaled by 1000 (millions of seconds).
pub(super) fn parse_seconds(text: &str) -> u64 {
    let text = text.trim();
    if text.is_empty() {
        return 0;
    }
    if text.len() == 7 && text.bytes().all(|b| b.is_ascii_digit()) {
        return text
            .parse::<u64>()
            .ok()
            .and_then(|seconds| seconds.checked_mul(1000))
            .unwrap_or(0);
    }
    text.parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < i64::MAX as f64)
        .map(|seconds| seconds as u64)
        .unwrap_or(0)
}

/// One section-per-achievement entry.
fn section_unlock(pairs: &[(String, String)]) -> LocalUnlock {
    let achieved = ACHIEVED_KEYS.iter().find_map(|key| get(pairs, key));
    let earned = achieved.is_some_and(truthy);
    let time = if earned {
        TIME_KEYS
            .iter()
            .find_map(|key| get(pairs, key))
            .map(parse_seconds)
            .unwrap_or(0)
    } else {
        0
    };
    let number = |key: &str| -> f32 {
        get(pairs, key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0.0)
    };
    LocalUnlock {
        earned,
        time,
        progress: progress(number("CurProgress"), number("MaxProgress")),
    }
}

/// The player's unlocks in a section-per-achievement INI file: CODEX, RUNE,
/// OnlineFix, CreamAPI, SmartSteamEmu, Anadius and RLE. `[SteamAchievements]`
/// and other sections without an achieved/progress key are ignored.
pub fn sections_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        let name = section.trim();
        if name.is_empty() {
            continue;
        }
        let achieved = ACHIEVED_KEYS.iter().any(|key| get(&pairs, key).is_some());
        let has_progress =
            get(&pairs, "CurProgress").is_some() || get(&pairs, "MaxProgress").is_some();
        if !achieved && !has_progress {
            continue;
        }
        merge(&mut unlocks, name.to_string(), section_unlock(&pairs));
    }
    unlocks
}

/// The player's unlocks in a CODEX or RUNE `achievements.ini`. Every non-empty
/// section except `[SteamAchievements]` is kept, even without an unlock key.
pub fn codex_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        let name = section.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("SteamAchievements") {
            continue;
        }
        merge(&mut unlocks, name.to_string(), section_unlock(&pairs));
    }
    unlocks
}

/// The player's unlocks in SKIDROW's `achiev.ini` (`[Achievements]` with
/// `name=1@...@time`).
pub fn skidrow_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        if !section.eq_ignore_ascii_case("Achievements") {
            continue;
        }
        for (name, value) in pairs {
            let name = name.trim();
            let mut parts = value.split('@');
            if name.is_empty() || parts.next() != Some("1") {
                continue;
            }
            let time = parts.next_back().map(parse_seconds).unwrap_or(0);
            merge(
                &mut unlocks,
                name.to_string(),
                LocalUnlock {
                    earned: true,
                    time,
                    progress: None,
                },
            );
        }
    }
    unlocks
}

/// Little-endian u32 from the first four bytes of a hex string.
pub(super) fn hex_u32_le(text: &str) -> Option<u32> {
    let mut bytes = Vec::with_capacity(4);
    for chunk in text.trim().as_bytes().chunks_exact(2).take(4) {
        let pair = std::str::from_utf8(chunk).ok()?;
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
    }
    let bytes: [u8; 4] = bytes.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// RLD!'s hex `State`/`Time` sections: a section per achievement with `State`
/// and `Time` as little-endian hex, skipping the `[Steam]` section.
pub fn hex_state_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        let name = section.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("Steam") {
            continue;
        }
        let Some(state) = get(&pairs, "State") else {
            continue;
        };
        if hex_u32_le(state) != Some(1) {
            continue;
        }
        let time = get(&pairs, "Time")
            .and_then(hex_u32_le)
            .map(u64::from)
            .unwrap_or(0);
        merge(
            &mut unlocks,
            name.to_string(),
            LocalUnlock {
                earned: true,
                time,
                progress: None,
            },
        );
    }
    unlocks
}

/// 3DMGAME's separate `[State]` and `[Time]` sections, where the state is
/// `0101` and the time is little-endian hex seconds.
pub fn state_time_unlocks(text: &str) -> Unlocks {
    let sections = ini(text);
    let pairs = |wanted: &'static str| {
        sections
            .iter()
            .filter(move |(name, _)| name.eq_ignore_ascii_case(wanted))
            .flat_map(|(_, pairs)| pairs)
    };
    let mut times = std::collections::HashMap::new();
    for (name, value) in pairs("Time") {
        if let Some(time) = hex_u32_le(value).filter(|time| *time > 0) {
            let previous = times.entry(name.to_ascii_lowercase()).or_insert(time);
            *previous = time.min(*previous);
        }
    }
    let mut unlocks = Unlocks::new();
    for (name, value) in pairs("State") {
        let name = name.trim();
        if name.is_empty() || !(value.trim() == "0101" || truthy(value)) {
            continue;
        }
        let time = times
            .get(&name.to_ascii_lowercase())
            .copied()
            .map(u64::from)
            .unwrap_or(0);
        merge(
            &mut unlocks,
            name.to_string(),
            LocalUnlock {
                earned: true,
                time,
                progress: None,
            },
        );
    }
    unlocks
}

/// `.1911`'s text format: `name 1 time` per line.
pub fn text_lines_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        if parts.next() != Some("1") {
            continue;
        }
        let time = parts.next().map(parse_seconds).unwrap_or(0);
        merge(
            &mut unlocks,
            name.to_string(),
            LocalUnlock {
                earned: true,
                time,
                progress: None,
            },
        );
    }
    unlocks
}

/// UserStats' `[ACHIEVEMENTS]` section, where each value is an inline record
/// such as `{unlocked = true, time = 1700000000}`.
pub fn user_stats_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        if !section.eq_ignore_ascii_case("ACHIEVEMENTS") {
            continue;
        }
        for (name, value) in pairs {
            let name = name.trim().trim_matches('"');
            if name.is_empty() {
                continue;
            }
            let lower = value.to_ascii_lowercase();
            let unlocked = lower
                .split(|c: char| {
                    !(c.is_ascii_alphanumeric() || c == '=' || c == '_' || c.is_whitespace())
                })
                .any(|part| {
                    let Some((key, value)) = part.split_once('=') else {
                        return false;
                    };
                    key.trim() == "unlocked" && value.trim() == "true"
                });
            if !unlocked {
                continue;
            }
            let time = lower
                .split(['{', ',', '}'])
                .find_map(|part| {
                    let (key, value) = part.split_once('=')?;
                    let key = key.trim().rsplit(char::is_whitespace).next()?;
                    if key != "time" {
                        return None;
                    }
                    let digits: String = value
                        .trim()
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    (!digits.is_empty()).then_some(digits)
                })
                .map(|time| parse_seconds(&time))
                .unwrap_or(0);
            merge(
                &mut unlocks,
                name.to_string(),
                LocalUnlock {
                    earned: true,
                    time,
                    progress: None,
                },
            );
        }
    }
    unlocks
}
