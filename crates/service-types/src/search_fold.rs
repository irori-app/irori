//! Pure text-folding, sequel-numeral normalization, ASCII bitmask filtering,
//! and bounded OSA edit-distance primitives for [`super::SearchIndex`].

use std::borrow::Cow;

/// Typos a query word may hold: none for short words (they are prefixes
/// while typing), one from four letters, two from eight.
#[doc(hidden)]
pub fn allowed_typos(word: &str) -> u32 {
    match word.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Whether `tag_key(raw)` starts with `prefix` (already normalized by `tag_key`),
/// without allocating a temporary `String`.
#[doc(hidden)]
pub fn tag_key_starts_with(raw: &str, prefix: &str) -> bool {
    let mut raw_chars = raw
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase);
    for pc in prefix.chars() {
        if raw_chars.next() != Some(pc) {
            return false;
        }
    }
    true
}

/// Case-insensitive ASCII subsequence check (`needle` bytes appear in order
/// inside `haystack`). Only called when both strings are guaranteed ASCII.
#[doc(hidden)]
pub fn is_ascii_subseq_ci(haystack: &[u8], needle: &[u8]) -> bool {
    let mut iter = haystack.iter();
    for &nb in needle {
        let target = nb.to_ascii_lowercase();
        if !iter.any(|&hb| hb.to_ascii_lowercase() == target) {
            return false;
        }
    }
    true
}

/// 36-bit presence mask for folded ASCII letters (`a-z`) and digits (`0-9`).
#[doc(hidden)]
pub fn ascii_alnum_mask(bytes: &[u8]) -> u64 {
    let mut mask = 0u64;
    for &b in bytes {
        match b {
            b'a'..=b'z' => mask |= 1u64 << (b - b'a'),
            b'0'..=b'9' => mask |= 1u64 << (26 + (b - b'0')),
            _ => {}
        }
    }
    mask
}

/// Typos between query word `q` (with precomputed ASCII mask `q_mask`) and
/// field word `w`, comparing against the whole word and against its start
/// (a word still being typed), when within `allowed`.
#[doc(hidden)]
pub fn word_distance_with_mask(q: &str, q_mask: u64, w: &str, allowed: u32) -> Option<u32> {
    if q.is_ascii() && w.is_ascii() {
        let qb = q.as_bytes();
        let wb = w.as_bytes();
        if wb.len() + (allowed as usize) < qb.len() {
            return None;
        }
        // Any valid prefix `wb[..len]` has `len <= qb.len() + allowed`; every
        // distinct byte in `qb` absent from `wb[..max_len]` costs >= 1 edit.
        let max_len = (qb.len() + allowed as usize).min(wb.len());
        let w_mask = ascii_alnum_mask(wb.get(..max_len).unwrap_or(wb));
        if (q_mask & !w_mask).count_ones() > allowed {
            return None;
        }
        return word_distance_slice(qb, wb, allowed);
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
    if s.is_ascii() {
        let mut out = String::with_capacity(s.len());
        let mut space = true;
        for &b in s.as_bytes() {
            match b {
                b'a'..=b'z' | b'0'..=b'9' => {
                    out.push(b as char);
                    space = false;
                }
                b'A'..=b'Z' => {
                    out.push((b + 32) as char);
                    space = false;
                }
                b'&' => {
                    if !space {
                        out.push(' ');
                    }
                    out.push_str("and ");
                    space = true;
                }
                b'\'' | b'`' => {}
                _ => {
                    if !space {
                        out.push(' ');
                        space = true;
                    }
                }
            }
        }
        if out.ends_with(' ') {
            out.pop();
        }
        return out;
    }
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

const ROMAN: [&str; 21] = [
    "", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv",
    "xv", "xvi", "xvii", "xviii", "xix", "xx",
];
const DIGITS: [&str; 21] = [
    "", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20",
];

/// Fast zero-alloc check for ASCII titles against a pre-folded space-separated
/// word string, calling `fallback` for non-ASCII or long words.
#[doc(hidden)]
pub fn steam_folded_title_matches_with(
    raw: &str,
    expected: &str,
    fallback: impl FnOnce(&str) -> String,
) -> bool {
    if !raw.is_ascii() {
        return fallback(raw) == expected;
    }
    let mut exp = (!expected.is_empty()).then(|| expected.split(' '));
    let (mut word, mut wlen) = ([0u8; 64], 0usize);
    let flush = |buf: &[u8], exp: &mut Option<std::str::Split<'_, char>>| -> bool {
        let s = std::str::from_utf8(buf).unwrap_or("");
        let mapped = ROMAN
            .get(2..=13)
            .and_then(|r| r.iter().position(|x| *x == s))
            .and_then(|i| DIGITS.get(i + 2).copied())
            .unwrap_or(s);
        exp.as_mut().and_then(Iterator::next) == Some(mapped)
    };
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() {
            let Some(slot) = word.get_mut(wlen) else {
                return fallback(raw) == expected;
            };
            *slot = b.to_ascii_lowercase();
            wlen += 1;
        } else if !matches!(b, b'\'' | b'`') {
            if wlen > 0 && !flush(word.get(..wlen).unwrap_or(&[]), &mut exp) {
                return false;
            }
            wlen = 0;
            if b == b'&' && exp.as_mut().and_then(Iterator::next) != Some("and") {
                return false;
            }
        }
    }
    if wlen > 0 && !flush(word.get(..wlen).unwrap_or(&[]), &mut exp) {
        return false;
    }
    exp.as_mut().and_then(Iterator::next).is_none()
}

const DIGITS_CODE_OFFSET: u8 = 21;

/// Compact code for [`other_spelling`]: `0` = none, `2..=20` = `ROMAN[code]`,
/// `23..=41` = `DIGITS[code - DIGITS_CODE_OFFSET]`.
#[doc(hidden)]
pub fn other_spelling_code(word: &str, position: usize) -> u8 {
    let bytes = word.as_bytes();
    let Some(&first) = bytes.first() else {
        return 0;
    };
    if first.is_ascii_digit() {
        let n = match bytes {
            [d] => usize::from(d - b'0'),
            [d1, d2] if d2.is_ascii_digit() => usize::from(d1 - b'0') * 10 + usize::from(d2 - b'0'),
            _ => return 0,
        };
        return if (2..ROMAN.len()).contains(&n) {
            n as u8
        } else {
            0
        };
    }
    if !matches!(first, b'i' | b'v' | b'x') || bytes.len() > 5 {
        return 0;
    }
    match ROMAN.iter().position(|r| *r == word) {
        Some(n) if n >= 2 && (word.len() > 1 || position > 0) => DIGITS_CODE_OFFSET + n as u8,
        _ => 0,
    }
}

/// Decode a compact code produced by [`other_spelling_code`].
#[doc(hidden)]
pub fn spelling_from_code(code: u8) -> Option<&'static str> {
    if code == 0 {
        None
    } else if code < DIGITS_CODE_OFFSET {
        ROMAN.get(usize::from(code)).copied()
    } else {
        DIGITS.get(usize::from(code - DIGITS_CODE_OFFSET)).copied()
    }
}

/// Whether `code` encodes a digit spelling (for a Roman numeral source word).
#[doc(hidden)]
pub fn is_digit_code(code: u8) -> bool {
    code > DIGITS_CODE_OFFSET
}

/// The other spelling of a sequel number: digits for a Roman numeral and
/// the numeral for digits, from 2 to 20. "I", and a lone "V" or "X" as the
/// first word, are words rather than numbers.
#[doc(hidden)]
pub fn other_spelling(word: &str, position: usize) -> Option<&'static str> {
    spelling_from_code(other_spelling_code(word, position))
}

fn is_camel_break(p: char, c: char) -> bool {
    (p.is_lowercase() && c.is_uppercase())
        || (p.is_alphabetic() && c.is_ascii_digit())
        || (p.is_ascii_digit() && c.is_alphabetic())
}

/// "TheWitcher3" → "The Witcher 3", for folder names. Borrows when no split is needed.
#[doc(hidden)]
pub fn split_camel(s: &str) -> Cow<'_, str> {
    let mut prev: Option<char> = None;
    if !s.chars().any(|c| {
        let hit = prev.is_some_and(|p| is_camel_break(p, c));
        prev = Some(c);
        hit
    }) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if prev.is_some_and(|p| is_camel_break(p, c)) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    Cow::Owned(out)
}
