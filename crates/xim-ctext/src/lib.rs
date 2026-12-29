//! X11 COMPOUND_TEXT encoder and decoder.

#![no_std]

extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "std")]
use std::io::{self, Write};

const ESC: u8 = 0x1B;
const STX: u8 = 0x02;
const UTF8_START: &[u8] = &[ESC, 0x25, 0x47];
const UTF8_END: &[u8] = &[ESC, 0x25, 0x40];

/// Wrapper for reduce allocation
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct CText<'s> {
    utf8: &'s str,
}

impl<'s> fmt::Debug for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> fmt::Display for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> CText<'s> {
    pub const fn new(utf8: &'s str) -> Self {
        Self { utf8 }
    }

    pub const fn len(self) -> usize {
        self.utf8.len() + UTF8_START.len() + UTF8_END.len()
    }

    pub const fn is_empty(self) -> bool {
        self.utf8.is_empty()
    }

    #[cfg(feature = "std")]
    pub fn write(self, mut out: impl Write) -> io::Result<usize> {
        let mut writed = 0;
        writed += out.write(UTF8_START)?;
        writed += out.write(self.utf8.as_bytes())?;
        writed += out.write(UTF8_END)?;
        Ok(writed)
    }
}

/// Encoding utf8 to COMPOUND_TEXT with utf8 escape
pub fn utf8_to_compound_text(text: &str) -> Vec<u8> {
    let mut ret = Vec::with_capacity(text.len() + UTF8_START.len() + UTF8_END.len());
    ret.extend_from_slice(UTF8_START);
    ret.extend_from_slice(text.as_bytes());
    ret.extend_from_slice(UTF8_END);
    ret
}

#[derive(Debug, Clone)]
pub enum DecodeError {
    InvalidEncoding,
    UnsupportedEncoding,
    Utf8Error(alloc::string::FromUtf8Error),
}

impl From<alloc::string::FromUtf8Error> for DecodeError {
    fn from(err: alloc::string::FromUtf8Error) -> Self {
        DecodeError::Utf8Error(err)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEncoding => write!(f, "Invalid compound text"),
            Self::UnsupportedEncoding => write!(f, "This encoding is not supported yet"),
            Self::Utf8Error(e) => write!(f, "Not a valid utf8 {}", e),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlEncoding {
    Ascii,
    JisX0201Roman,
    JisX0208,
}

#[derive(Clone, Copy)]
enum GrEncoding {
    Iso8859_1,
    JisX0201Katakana,
    SingleByte(&'static encoding_rs::Encoding),
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn decode_with_decoder(
    decoder: &mut encoding_rs::Decoder,
    out: &mut String,
    mut input: &[u8],
    last: bool,
) {
    loop {
        let (result, read, _) = decoder.decode_to_string(input, out, last);
        input = match input.get(read..) {
            Some(rest) => rest,
            None => &[],
        };
        match result {
            encoding_rs::CoderResult::InputEmpty => break,
            encoding_rs::CoderResult::OutputFull => {
                let extra = decoder
                    .max_utf8_buffer_length(input.len())
                    .unwrap_or(16)
                    .max(16);
                out.reserve(extra);
            }
        }
    }
}

fn decode_jis_x0208_run(run: &[u8], out: &mut String) {
    if run.is_empty() {
        return;
    }
    let mut decoder = encoding_rs::ISO_2022_JP.new_decoder_without_bom_handling();
    decode_with_decoder(&mut decoder, out, &[ESC, 0x24, 0x42], false);
    decode_with_decoder(&mut decoder, out, run, false);
    decode_with_decoder(&mut decoder, out, &[ESC, 0x28, 0x42], true);
}

fn decode_gr_run(gr: GrEncoding, run: &[u8], out: &mut String) {
    match gr {
        GrEncoding::Iso8859_1 => {
            for &b in run {
                out.push(char::from(b));
            }
        }
        GrEncoding::JisX0201Katakana => {
            for &b in run {
                if (0xA1..=0xDF).contains(&b) {
                    if let Some(ch) = char::from_u32(0xFF61 + u32::from(b - 0xA1)) {
                        out.push(ch);
                    }
                } else {
                    out.push(char::from(b));
                }
            }
        }
        GrEncoding::SingleByte(encoding) => {
            let mut decoder = encoding.new_decoder_without_bom_handling();
            decode_with_decoder(&mut decoder, out, run, true);
        }
    }
}

fn decode_utf8_slice(slice: &[u8], out: &mut String, strict: bool) -> Result<(), DecodeError> {
    if strict {
        match core::str::from_utf8(slice) {
            Ok(s) => out.push_str(s),
            Err(_) => {
                let _ = String::from_utf8(slice.to_vec())?;
            }
        }
    } else {
        out.push_str(&String::from_utf8_lossy(slice));
    }
    Ok(())
}

fn gr_encoding_for_iso8859_final(final_byte: u8) -> Option<GrEncoding> {
    match final_byte {
        b'A' => Some(GrEncoding::Iso8859_1),
        b'B' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_2)),
        b'C' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_3)),
        b'D' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_4)),
        b'F' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_7)),
        b'G' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_6)),
        b'H' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_8)),
        b'L' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_5)),
        b'M' => Some(GrEncoding::SingleByte(encoding_rs::WINDOWS_1254)),
        b'T' => Some(GrEncoding::SingleByte(encoding_rs::WINDOWS_874)),
        b'V' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_10)),
        b'Y' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_13)),
        b'_' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_14)),
        b'b' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_15)),
        b'f' => Some(GrEncoding::SingleByte(encoding_rs::ISO_8859_16)),
        _ => None,
    }
}

/// Skip an unknown or unsupported ISO-2022 escape sequence starting at `bytes[0] == ESC`.
/// Always returns at least 1 so callers strictly make progress.
fn skip_escape_sequence(rest: &[u8]) -> usize {
    let mut len = 1;
    while let Some(&b) = rest.get(len) {
        if (0x20..=0x2F).contains(&b) {
            len += 1;
        } else {
            if (0x30..=0x7E).contains(&b) {
                len += 1;
            }
            break;
        }
    }
    len
}

fn decode_extended_segment(
    rest: &[u8],
    out: &mut String,
    strict: bool,
) -> Result<usize, DecodeError> {
    // Format: ESC % / <g> <M> <L> <encoding-name> STX <data>
    if rest.len() < 6 {
        return if strict {
            Err(DecodeError::InvalidEncoding)
        } else {
            Ok(rest.len())
        };
    }
    let octet_mode = rest[3];
    let high = rest[4];
    let low = rest[5];
    if !(b'0'..=b'4').contains(&octet_mode) || high < 0x80 || low < 0x80 {
        return if strict {
            Err(DecodeError::InvalidEncoding)
        } else {
            Ok(skip_escape_sequence(rest))
        };
    }

    let payload_len = (usize::from(high & 0x7F) << 7) | usize::from(low & 0x7F);
    let total_len = match 6usize.checked_add(payload_len) {
        Some(total) if total <= rest.len() => total,
        _ => {
            return if strict {
                Err(DecodeError::InvalidEncoding)
            } else {
                Ok(rest.len())
            };
        }
    };

    let payload = &rest[6..total_len];
    let stx_pos = match payload.iter().position(|&b| b == STX) {
        Some(pos) => pos,
        None => {
            return if strict {
                Err(DecodeError::InvalidEncoding)
            } else {
                Ok(total_len)
            };
        }
    };

    let enc_name = &payload[..stx_pos];
    let data = &payload[stx_pos + 1..];

    if enc_name.eq_ignore_ascii_case(b"utf-8") || enc_name.eq_ignore_ascii_case(b"utf8") {
        decode_utf8_slice(data, out, strict)?;
        return Ok(total_len);
    }

    if let Some(encoding) = encoding_rs::Encoding::for_label(enc_name) {
        let mut decoder = encoding.new_decoder_without_bom_handling();
        decode_with_decoder(&mut decoder, out, data, true);
        return Ok(total_len);
    }

    if strict {
        Err(DecodeError::UnsupportedEncoding)
    } else {
        Ok(total_len)
    }
}

fn decode_compound_text(bytes: &[u8], strict: bool) -> Result<String, DecodeError> {
    if bytes.is_empty() {
        return Ok(String::new());
    }

    let mut out = String::with_capacity(bytes.len());
    let mut gl = GlEncoding::Ascii;
    let mut gr = GrEncoding::Iso8859_1;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];

        if b == ESC {
            let rest = &bytes[i..];

            // UTF-8 mode: ESC % G ... [ESC % @]
            if rest.starts_with(UTF8_START) {
                let after_start = &rest[UTF8_START.len()..];
                if let Some(rel_end) = find_subslice(after_start, UTF8_END) {
                    decode_utf8_slice(&after_start[..rel_end], &mut out, strict)?;
                    i += UTF8_START.len() + rel_end + UTF8_END.len();
                } else {
                    // Unterminated UTF-8 segment: decode safely through EOF without underflow.
                    decode_utf8_slice(after_start, &mut out, strict)?;
                    i = bytes.len();
                }
                continue;
            }

            // Return from UTF-8 mode outside an active UTF-8 segment: no-op.
            if rest.starts_with(UTF8_END) {
                i += UTF8_END.len();
                continue;
            }

            // Extended segment: ESC % / <g> <M> <L> <encoding> STX <data>
            if rest.starts_with(&[ESC, 0x25, 0x2F]) {
                let consumed = decode_extended_segment(rest, &mut out, strict)?;
                i += consumed;
                continue;
            }

            // Designate 94-char set into GL: ESC ( <final>
            if rest.len() >= 3 && rest[1] == 0x28 {
                match rest[2] {
                    b'B' => {
                        gl = GlEncoding::Ascii;
                        i += 3;
                        continue;
                    }
                    b'J' => {
                        gl = GlEncoding::JisX0201Roman;
                        i += 3;
                        continue;
                    }
                    f if (0x30..=0x7E).contains(&f) => {
                        if strict {
                            return Err(DecodeError::UnsupportedEncoding);
                        }
                        i += 3;
                        continue;
                    }
                    _ => {
                        if strict {
                            return Err(DecodeError::InvalidEncoding);
                        }
                        i += skip_escape_sequence(rest);
                        continue;
                    }
                }
            }

            // Designate 94-char set into GR: ESC ) <final>
            if rest.len() >= 3 && rest[1] == 0x29 {
                match rest[2] {
                    b'I' => {
                        gr = GrEncoding::JisX0201Katakana;
                        i += 3;
                        continue;
                    }
                    f if (0x30..=0x7E).contains(&f) => {
                        if strict {
                            return Err(DecodeError::UnsupportedEncoding);
                        }
                        i += 3;
                        continue;
                    }
                    _ => {
                        if strict {
                            return Err(DecodeError::InvalidEncoding);
                        }
                        i += skip_escape_sequence(rest);
                        continue;
                    }
                }
            }

            // Designate 96-char set into GR: ESC - <final> (ISO-8859-1..16)
            if rest.len() >= 3 && rest[1] == 0x2D {
                if let Some(next_gr) = gr_encoding_for_iso8859_final(rest[2]) {
                    gr = next_gr;
                    i += 3;
                    continue;
                }
                if (0x30..=0x7E).contains(&rest[2]) {
                    if strict {
                        return Err(DecodeError::UnsupportedEncoding);
                    }
                    i += 3;
                    continue;
                }
                if strict {
                    return Err(DecodeError::InvalidEncoding);
                }
                i += skip_escape_sequence(rest);
                continue;
            }

            // Designate multibyte 94^N set into GL: ESC $ ( <final> or ESC $ B / ESC $ @
            if rest.len() >= 2 && rest[1] == 0x24 {
                if rest.len() >= 4 && rest[2] == 0x28 {
                    match rest[3] {
                        b'B' | b'@' => {
                            gl = GlEncoding::JisX0208;
                            i += 4;
                            continue;
                        }
                        f if (0x30..=0x7E).contains(&f) => {
                            if strict {
                                return Err(DecodeError::UnsupportedEncoding);
                            }
                            i += 4;
                            continue;
                        }
                        _ => {
                            if strict {
                                return Err(DecodeError::InvalidEncoding);
                            }
                            i += skip_escape_sequence(rest);
                            continue;
                        }
                    }
                } else if rest.len() >= 3 && (rest[2] == b'B' || rest[2] == b'@') {
                    gl = GlEncoding::JisX0208;
                    i += 3;
                    continue;
                } else if rest.len() >= 4 && rest[2] == 0x29 && (0x30..=0x7E).contains(&rest[3]) {
                    if strict {
                        return Err(DecodeError::UnsupportedEncoding);
                    }
                    i += 4;
                    continue;
                }
            }

            // Unknown or truncated escape sequence.
            if strict {
                let consumed = skip_escape_sequence(rest);
                let ends_with_final = consumed >= 2
                    && rest
                        .get(consumed - 1)
                        .map_or(false, |&last| (0x30..=0x7E).contains(&last));
                return Err(if ends_with_final {
                    DecodeError::UnsupportedEncoding
                } else {
                    DecodeError::InvalidEncoding
                });
            }
            i += skip_escape_sequence(rest);
            continue;
        }

        // GL / C0 bytes (0x00..=0x7F, excluding ESC handled above).
        if b < 0x80 {
            if gl == GlEncoding::JisX0208 && (0x21..=0x7E).contains(&b) {
                let start = i;
                while i < bytes.len() && (0x21..=0x7E).contains(&bytes[i]) {
                    i += 1;
                }
                decode_jis_x0208_run(&bytes[start..i], &mut out);
                continue;
            }

            match gl {
                GlEncoding::JisX0201Roman if b == 0x5C => out.push('¥'),
                GlEncoding::JisX0201Roman if b == 0x7E => out.push('‾'),
                _ => out.push(char::from(b)),
            }
            i += 1;
            continue;
        }

        // GR bytes (0xA0..=0xFF): default ISO-8859-1 (Latin-1) per X11 COMPOUND_TEXT spec.
        if b >= 0xA0 {
            let start = i;
            while i < bytes.len() && bytes[i] >= 0xA0 {
                i += 1;
            }
            decode_gr_run(gr, &bytes[start..i], &mut out);
            continue;
        }

        // C1 control bytes (0x80..=0x9F).
        out.push(char::from(b));
        i += 1;
    }

    Ok(out)
}

/// Decode X11 `COMPOUND_TEXT` bytes to a UTF-8 `String`.
///
/// Follows the X11 Compound Text initial state (GL = ASCII, GR = ISO-8859-1)
/// and supports mixed segments with UTF-8 (`ESC % G ... ESC % @`),
/// ISO-8859 GR designations (`ESC - A..f`), ASCII/JIS GL designations
/// (`ESC ( B`, `ESC ( J`, `ESC $ ( B`), and extended segments (`ESC % /`).
pub fn compound_text_to_utf8(bytes: &[u8]) -> Result<String, DecodeError> {
    decode_compound_text(bytes, true)
}

/// Lossy, infallible decoder for X11 `COMPOUND_TEXT` bytes.
///
/// Decodes all valid segments, replaces invalid UTF-8 bytes with `U+FFFD`,
/// and skips unknown or truncated escape sequences without panicking.
pub fn compound_text_to_utf8_lossy(bytes: &[u8]) -> String {
    match decode_compound_text(bytes, false) {
        Ok(s) => s,
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_pure_ascii() {
        assert_eq!(compound_text_to_utf8(b"").unwrap(), "");
        assert_eq!(
            compound_text_to_utf8(b"Hello, X11!\t\n").unwrap(),
            "Hello, X11!\t\n"
        );
    }

    #[test]
    fn default_latin1_dead_keys_and_accents() {
        // Issue #1105: XIM dead acute accent sends [180] (0xB4 = '´') in Latin-1.
        assert_eq!(compound_text_to_utf8(&[180]).unwrap(), "´");
        assert_eq!(compound_text_to_utf8(&[0xE9]).unwrap(), "é");
        assert_eq!(compound_text_to_utf8(&[0xE7]).unwrap(), "ç");
        assert_eq!(compound_text_to_utf8(b"caf\xe9 cora\xe7\xe3o").unwrap(), "café coração");
    }

    #[test]
    fn korean_utf8_segment() {
        const UTF8: &str = "가나다";
        const COMP: &[u8] = &[
            27, 37, 71, 234, 176, 128, 235, 130, 152, 235, 139, 164, 27, 37, 64,
        ];
        assert_eq!(utf8_to_compound_text(UTF8), COMP);
        assert_eq!(compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_2022_jp_and_ascii_return() {
        const UTF8: &str = "東京";
        const COMP: &[u8] = &[27, 36, 40, 66, 69, 108, 53, 126];
        assert_eq!(compound_text_to_utf8(COMP).unwrap(), UTF8);

        let mixed = b"City: \x1b$(BEl5~\x1b(B (caf\xe9)";
        assert_eq!(compound_text_to_utf8(mixed).unwrap(), "City: 東京 (café)");
    }

    #[test]
    fn mixed_latin1_and_utf8_segments() {
        let mut mixed = Vec::new();
        mixed.extend_from_slice(b"Ol\xe1 ");
        mixed.extend_from_slice(&utf8_to_compound_text("🎮 가나다"));
        mixed.extend_from_slice(b" \xb4 \xe7\xe9");
        assert_eq!(compound_text_to_utf8(&mixed).unwrap(), "Olá 🎮 가나다 ´ çé");
    }

    #[test]
    fn explicit_iso8859_and_ascii_escapes() {
        // Explicit ESC ( B (ASCII GL) and ESC - A (ISO-8859-1 GR).
        assert_eq!(
            compound_text_to_utf8(b"\x1b(B\x1b-A\xb4\xe9\xe7").unwrap(),
            "´éç"
        );

        // ISO-8859-2 (ESC - B): 0xA1 = Ą, 0xB1 = ą
        assert_eq!(compound_text_to_utf8(b"\x1b-B\xa1\xb1").unwrap(), "Ąą");

        // ISO-8859-7 Greek (ESC - F): 0xC1 = Α, 0xE1 = α, then back to Latin-1 (ESC - A): 0xE9 = é
        assert_eq!(
            compound_text_to_utf8(b"\x1b-F\xc1\xe1\x1b-A\xe9").unwrap(),
            "Ααé"
        );

        // ISO-8859-5 Cyrillic (ESC - L): 0xB0 = А, 0xD0 = а
        assert_eq!(compound_text_to_utf8(b"\x1b-L\xb0\xd0").unwrap(), "Аа");

        // ISO-8859-9 Turkish (ESC - M): 0xD0 = Ğ, 0xDD = İ, 0xDE = Ş
        assert_eq!(compound_text_to_utf8(b"\x1b-M\xd0\xdd\xde").unwrap(), "ĞİŞ");

        // ISO-8859-15 (ESC - b): 0xA4 = €
        assert_eq!(compound_text_to_utf8(b"\x1b-b\xa4").unwrap(), "€");
    }

    #[test]
    fn extended_segment_utf8() {
        // ESC % / 0 <M=0x80> <L=0x88> "utf-8" STX "é" (len = 5 + 1 + 2 = 8)
        let seg = b"\x1b%/0\x80\x88utf-8\x02\xc3\xa9";
        assert_eq!(compound_text_to_utf8(seg).unwrap(), "é");
    }

    #[test]
    fn truncated_and_unterminated_utf8_escapes_never_panic() {
        // Fewer than 3 bytes after ESC % G previously panicked via `left.len() - 3`.
        assert_eq!(compound_text_to_utf8(b"\x1b%G").unwrap(), "");
        assert_eq!(compound_text_to_utf8(b"\x1b%Ga").unwrap(), "a");
        assert_eq!(compound_text_to_utf8(b"\x1b%Gab").unwrap(), "ab");
        // Valid UTF-8 without closing ESC % @.
        assert_eq!(compound_text_to_utf8(b"\x1b%G\xc3\xa9").unwrap(), "é");
        // Stray ESC % @ outside UTF-8 mode.
        assert_eq!(compound_text_to_utf8(b"a\x1b%@b").unwrap(), "ab");
    }

    #[test]
    fn invalid_utf8_and_unknown_or_malformed_escapes_never_panic() {
        // Invalid UTF-8 inside ESC % G ... ESC % @
        assert!(matches!(
            compound_text_to_utf8(b"\x1b%G\xff\xfe\x1b%@"),
            Err(DecodeError::Utf8Error(_))
        ));
        assert_eq!(
            compound_text_to_utf8_lossy(b"ok:\x1b%G\xff\x1b%@!\xe9"),
            "ok:\u{FFFD}!é"
        );

        // Truncated UTF-8 at EOF inside ESC % G
        assert!(matches!(
            compound_text_to_utf8(b"\x1b%G\xc3"),
            Err(DecodeError::Utf8Error(_))
        ));
        assert_eq!(compound_text_to_utf8_lossy(b"\x1b%G\xc3"), "\u{FFFD}");

        // Truncated escape prefixes
        for malformed in [
            &b"\x1b"[..],
            &b"abc\x1b"[..],
            &b"\x1b%"[..],
            &b"\x1b("[..],
            &b"\x1b-"[..],
            &b"\x1b$"[..],
            &b"\x1b$("[..],
            &b"\x1b%/"[..],
            &b"\x1b%/0\x80\x90abc"[..],
        ] {
            assert!(
                matches!(compound_text_to_utf8(malformed), Err(DecodeError::InvalidEncoding)),
                "expected InvalidEncoding for {:?}",
                malformed
            );
            let _ = compound_text_to_utf8_lossy(malformed);
        }

        // Unknown / unsupported escape sequences
        for unsupported in [
            &b"\x1b$(A\x21\x21"[..],
            &b"\x1b$(C\x21\x21"[..],
            &b"\x1b-Z\xe9"[..],
            &b"\x1b+Xabc"[..],
            &b"\x1b?Xabc"[..],
        ] {
            assert!(
                matches!(
                    compound_text_to_utf8(unsupported),
                    Err(DecodeError::UnsupportedEncoding)
                ),
                "expected UnsupportedEncoding for {:?}",
                unsupported
            );
            let _ = compound_text_to_utf8_lossy(unsupported);
        }

        assert_eq!(compound_text_to_utf8_lossy(b"\x1b-Z\xe9"), "é");
        // 3-byte unknown ISO-2022 escape (intermediate 0x2B '+' + final 0x58 'X').
        assert_eq!(compound_text_to_utf8_lossy(b"\x1b+Xabc"), "abc");
        // 2-byte unknown ISO-2022 escape (final 0x3F '?'), leaving "Xabc".
        assert_eq!(compound_text_to_utf8_lossy(b"\x1b?Xabc"), "Xabc");
    }
}
