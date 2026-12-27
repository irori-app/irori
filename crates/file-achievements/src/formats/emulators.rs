//! Text-only parsers. Decimal Unix timestamps and packed little-endian
//! times are selected by the record layout, never by the digits observed.
use super::{LocalUnlock, Unlocks, get, ini, merge, progress};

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

/// Unix seconds, milliseconds or microseconds. Seven-digit decimal
/// seconds need no adjustment. Bound the result to a ten-digit epoch.
pub(super) fn parse_seconds(text: &str) -> u64 {
    let Ok(value) = text.trim().parse::<f64>() else {
        return 0;
    };
    if !value.is_finite() || !(0.0..1e16).contains(&value) {
        return 0;
    }
    let units = if value >= 1e13 {
        1e6
    } else if value >= 1e10 {
        1e3
    } else {
        1.0
    };
    (value / units) as u64
}

pub(super) fn flag(value: &str) -> Option<bool> {
    let value = value.trim();
    if value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes") {
        Some(true)
    } else if value == "0"
        || value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("no")
    {
        Some(false)
    } else {
        None
    }
}

fn record(earned: bool, time: u64) -> LocalUnlock {
    LocalUnlock {
        earned,
        time: if earned { time } else { 0 },
        progress: None,
    }
}

fn sections(text: &str, codex: bool) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (name, pairs) in ini(text) {
        if name.is_empty()
            || [
                "SteamAchievements",
                "Steam",
                "Stats",
                "Settings",
                "General",
                "Achievements",
            ]
            .iter()
            .any(|k| name.eq_ignore_ascii_case(k))
        {
            continue;
        }
        let achieved = ACHIEVED_KEYS.iter().find_map(|key| get(&pairs, key));
        let number = |key: &str| {
            get(&pairs, key)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|n| n.is_finite())
        };
        let current = number("CurProgress");
        let max = number("MaxProgress");
        let time = TIME_KEYS.iter().find_map(|key| get(&pairs, key));
        let earned = match achieved {
            Some(v) => match flag(v) {
                Some(state) => state,
                None => continue,
            },
            None if current.is_some()
                || max.is_some()
                || codex && (pairs.is_empty() || time.is_some()) =>
            {
                false
            }
            None => continue,
        };
        let mut unlock = record(earned, time.map(parse_seconds).unwrap_or(0));
        unlock.progress = progress(current.unwrap_or_default(), max.unwrap_or_default());
        merge(&mut unlocks, name, unlock);
    }
    super::fold(unlocks)
}

pub fn sections_unlocks(text: &str) -> Unlocks {
    sections(text, false)
}
/// CODEX and RUNE also write empty sections for locked records.
pub fn codex_unlocks(text: &str) -> Unlocks {
    sections(text, true)
}

pub fn skidrow_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        if !section.eq_ignore_ascii_case("Achievements") {
            continue;
        }
        for (name, value) in pairs {
            let mut fields = value.split('@');
            let Some(state @ ("1" | "0")) = fields.next() else {
                continue;
            };
            let Some(_progress) = fields.next() else {
                continue;
            };
            let time = fields.next().map(parse_seconds).unwrap_or_default();
            if name.is_empty() || fields.next().is_some() {
                continue;
            }
            merge(&mut unlocks, name, record(state == "1", time));
        }
    }
    super::fold(unlocks)
}

pub(super) fn hex_u32_le(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 4];
    for (out, chunk) in bytes.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *out = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(u32::from_le_bytes(bytes))
}

pub fn hex_state_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (name, pairs) in ini(text) {
        if name.is_empty() || name.eq_ignore_ascii_case("Steam") {
            continue;
        }
        let Some(state @ (0 | 1)) = get(&pairs, "State").and_then(hex_u32_le) else {
            continue;
        };
        let time = get(&pairs, "Time").and_then(hex_u32_le).unwrap_or_default();
        merge(&mut unlocks, name, record(state == 1, u64::from(time)));
    }
    super::fold(unlocks)
}

/// Index all `[Time]` sections once, including repeated and mixed-case IDs.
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
        if name.is_empty() {
            continue;
        }
        let earned = match value.as_str() {
            "0101" => true,
            "0000" => false,
            other => match flag(other) {
                Some(v) => v,
                None => continue,
            },
        };
        let time = times
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or_default();
        merge(&mut unlocks, name.clone(), record(earned, u64::from(time)));
    }
    super::fold(unlocks)
}

/// .1911 uses an extensionless file, one record per line.
pub fn text_lines_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(name), Some(state @ ("0" | "1"))) = (fields.next(), fields.next()) else {
            continue;
        };
        let time = fields.next().map(parse_seconds).unwrap_or_default();
        if fields.next().is_none() && !name.starts_with(['#', ';']) {
            merge(&mut unlocks, name.to_owned(), record(state == "1", time));
        }
    }
    super::fold(unlocks)
}

fn inline(value: &str) -> Option<LocalUnlock> {
    let mut earned = None;
    let mut time = 0;
    for part in value.strip_prefix('{')?.strip_suffix('}')?.split(',') {
        let (key, value) = part.split_once('=')?;
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty() || value.is_empty() || value.contains(['=', '{', '}']) {
            return None;
        }
        if key.eq_ignore_ascii_case("unlocked") {
            if earned.is_some() {
                return None;
            }
            earned = Some(flag(value)?);
        } else if key.eq_ignore_ascii_case("time") {
            time = parse_seconds(value);
        }
    }
    Some(record(earned?, time))
}

pub fn user_stats_unlocks(text: &str) -> Unlocks {
    let mut unlocks = Unlocks::new();
    for (section, pairs) in ini(text) {
        if !section.eq_ignore_ascii_case("Achievements") {
            continue;
        }
        for (name, value) in pairs {
            let name = name.trim_matches('"').trim();
            if !name.is_empty()
                && let Some(unlock) = inline(&value)
            {
                merge(&mut unlocks, name.to_owned(), unlock);
            }
        }
    }
    super::fold(unlocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_units_are_numeric_and_hex_is_not_decimal() {
        for value in [
            "1700000000",
            "1700000000000",
            "1700000000000000",
            "0001700000000",
        ] {
            assert_eq!(parse_seconds(value), 1_700_000_000);
            let found = user_stats_unlocks(&format!(
                "[aChIeVeMeNtS]\nWIN={{TiMe={value},UnLocked=TRUE}}"
            ));
            assert_eq!(found["WIN"].time, 1_700_000_000);
        }
        for value in ["NaN", "inf", "-5", "1e99999", "18446744073709551616"] {
            assert_eq!(parse_seconds(value), 0);
        }
        for value in ["0000000", "000000001", "00000000ff", "+1000000", "ZZZZZZZZ"] {
            assert_eq!(hex_u32_le(value), None);
        }
        assert_eq!(hex_u32_le("00214365"), Some(0x65432100));
        assert_eq!(skidrow_unlocks("[Achievements]\na=1@50")["a"].time, 0);
    }

    #[test]
    fn aliases_keep_earliest_unlock_and_highest_progress() {
        let u = sections_unlocks(
            "[WIN]\nAchieved=1\nTime=200\n[win]\nUnlocked=true\nTime=100\n[Win]\nEarned=false\nCurProgress=3\nMaxProgress=4",
        );
        assert_eq!(u.len(), 1);
        assert_eq!(
            u["WIN"],
            LocalUnlock {
                earned: true,
                time: 100,
                progress: Some(0.75)
            }
        );
        assert!(codex_unlocks("[STATS]\nCount=2\n[Settings]\nID=1").is_empty());
        assert!(!codex_unlocks("[WIN]")["WIN"].earned);
    }

    #[test]
    fn user_stats_requires_complete_keys_and_records() {
        for value in [
            "unlocked=true",
            "{unlocked=tru",
            "{not_unlocked=true}",
            "{unlocked=true,unlocked=false}",
            "{unlocked=true time=1}",
        ] {
            assert!(user_stats_unlocks(&format!("[Achievements]\nA={value}")).is_empty());
        }
        let u = user_stats_unlocks("\u{feff}[Achievements]\nA={UNLOCKED=false,time=1700000000}");
        assert_eq!(u["A"], LocalUnlock::default());
    }
}
