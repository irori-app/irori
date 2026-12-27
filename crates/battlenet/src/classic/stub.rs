// SPDX-License-Identifier: GPL-3.0-or-later
//! Parser for Blizzard's legacy downloader stub metadata (`PSER` bencoded
//! torrent descriptor + `IKOC` piece server cookie).

use std::fs::File;
use std::path::{Component, Path, PathBuf};

use sha1::{Digest as _, Sha1};
use url::Url;

use crate::classic::TOME;
use crate::classic::io_at::read_exact_at;

/// Maximum accepted piece size in bencoded metadata (16 MiB; real pieces are 256 KiB).
const PIECE_LIMIT: u64 = 16 << 20;
const BENCODE_DEPTH: usize = 8;

/// Length in bytes of a SHA-1 piece digest.
pub(crate) const SHA1_LEN: usize = 20;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Described {
    pub(crate) path: PathBuf,
    pub(crate) size: u64,
    pub(crate) start: u64,
}

pub(crate) struct Part {
    pub(crate) in_piece: usize,
    pub(crate) in_file: u64,
    pub(crate) size: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StubMetadata {
    pub(crate) server: String,
    pub(crate) cookie: String,
    pub(crate) files: Vec<Described>,
    pub(crate) tome: usize,
    pub(crate) size: u64,
    pub(crate) piece: u64,
    pub(crate) hashes: Vec<u8>,
}

impl StubMetadata {
    /// Parse `PSER` + `IKOC` blocks from a downloaded legacy stub without executing it.
    pub(crate) fn read(program: &[u8], allow_loopback: bool) -> Option<Self> {
        let torrent = block(program, b"PSER")?;
        let cookie = std::str::from_utf8(block(program, b"IKOC")?).ok()?;
        let is_plain_cookie =
            |c: char| c.is_ascii_graphic() && !matches!(c, ';' | ',' | '"' | '\\');
        if !cookie.contains('=') || !cookie.chars().all(is_plain_cookie) {
            return None;
        }
        let (torrent, _) = Value::read(torrent, 0)?;
        if torrent.get("use pieces")?.number()? != 1 {
            return None;
        }
        let server = torrent
            .get("direct download")?
            .text()?
            .trim_end_matches('/');
        if !is_allowed_piece_server(server, allow_loopback) {
            return None;
        }
        let info = torrent.get("info")?;
        let piece = info
            .get("piece length")?
            .number()
            .filter(|size| (1..=PIECE_LIMIT).contains(size))?;
        let (files, size) = parse_file_list(info.get("files")?.list()?)?;
        let hashes = info.get("pieces")?.bytes()?.to_vec();
        let tome = files.iter().position(|file| file.path == Path::new(TOME))?;
        let fits = hashes.len() % SHA1_LEN == 0
            && (hashes.len() / SHA1_LEN) as u64 == size.div_ceil(piece);
        fits.then(|| Self {
            server: server.to_owned(),
            cookie: cookie.to_owned(),
            tome,
            files,
            size,
            piece,
            hashes,
        })
    }

    pub(crate) fn tome(&self) -> &Described {
        &self.files[self.tome]
    }

    pub(crate) fn pieces(&self) -> Vec<usize> {
        (0..self.hashes.len() / SHA1_LEN)
            .filter(|piece| self.part(*piece).is_some())
            .collect()
    }

    pub(crate) fn piece_size(&self, piece: usize) -> u64 {
        let offset = (piece as u64).saturating_mul(self.piece);
        self.piece.min(self.size.saturating_sub(offset))
    }

    pub(crate) fn pieces_bytes(&self, pieces: &[usize]) -> u64 {
        pieces.iter().map(|piece| self.piece_size(*piece)).sum()
    }

    pub(crate) fn tome_pieces_bytes(&self) -> u64 {
        self.pieces_bytes(&self.pieces())
    }

    pub(crate) fn piece_hash(&self, piece: usize) -> [u8; SHA1_LEN] {
        let start = piece.saturating_mul(SHA1_LEN);
        let mut out = [0u8; SHA1_LEN];
        if let Some(slice) = self.hashes.get(start..start.saturating_add(SHA1_LEN)) {
            out.copy_from_slice(slice);
        }
        out
    }

    pub(crate) fn is_right(&self, piece: usize, content: &[u8]) -> bool {
        Sha1::digest(content).as_slice() == self.piece_hash(piece)
    }

    pub(crate) fn part(&self, piece: usize) -> Option<Part> {
        let tome = self.tome();
        let start = (piece as u64).checked_mul(self.piece)?;
        let end = start.checked_add(self.piece_size(piece))?;
        let from = start.max(tome.start);
        let to = end.min(tome.start.checked_add(tome.size)?);
        (from < to).then_some(Part {
            in_piece: usize::try_from(from - start).ok()?,
            in_file: from - tome.start,
            size: usize::try_from(to - from).ok()?,
        })
    }

    pub(crate) fn is_piece_intact(&self, file: &File, piece: usize) -> bool {
        let Ok(size) = usize::try_from(self.piece_size(piece)) else {
            return false;
        };
        let Some(part) = self.part(piece).filter(|part| part.size == size) else {
            return false;
        };
        let mut content = vec![0; size];
        read_exact_at(file, &mut content, part.in_file).is_ok() && self.is_right(piece, &content)
    }
}

pub(crate) fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    parsed.host_str().is_some_and(|host| {
        matches!(
            host.to_ascii_lowercase().as_str(),
            "127.0.0.1" | "localhost" | "[::1]" | "::1"
        )
    })
}

pub(crate) fn is_name(name: &str) -> bool {
    !name.contains(['\\', '\0'])
        && matches!(
            Path::new(name).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(only)] if *only == name
        )
}

fn parse_file_list(entries: &[Value<'_>]) -> Option<(Vec<Described>, u64)> {
    let mut files = Vec::new();
    let mut size = 0u64;
    for file in entries {
        let length = file.get("length")?.number()?;
        let mut path = PathBuf::new();
        for part in file.get("path")?.list()? {
            path.push(part.text().filter(|name| is_name(name))?);
        }
        if path.as_os_str().is_empty() {
            return None;
        }
        files.push(Described {
            path,
            size: length,
            start: size,
        });
        size = size.checked_add(length)?;
    }
    Some((files, size))
}

/// Validate that the piece server URL belongs to Blizzard/Battle.net (or
/// loopback when `allow_loopback` is enabled for offline tests).
fn is_allowed_piece_server(url: &str, allow_loopback: bool) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    if allow_loopback
        && matches!(
            host_lower.as_str(),
            "127.0.0.1" | "localhost" | "[::1]" | "::1"
        )
    {
        return true;
    }
    if parsed.port().is_some() {
        return false;
    }
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    host_lower.chars().all(is_plain)
        && [
            ".blizzard.com",
            ".blizzard.com.edgesuite.net",
            ".battle.net",
        ]
        .iter()
        .any(|suffix| host_lower.ends_with(suffix) && host_lower.len() > suffix.len())
}

/// Read the trailing length-prefixed data block named `wanted` from a legacy stub.
fn block<'a>(program: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    let mut rest = program;
    loop {
        let (before, length) = rest.split_last_chunk::<4>()?;
        let (before, name) = before.split_last_chunk::<4>()?;
        let length = usize::try_from(i32::from_le_bytes(*length).checked_neg()?).ok()?;
        let start = before.len().checked_sub(length)?;
        if !name.iter().all(u8::is_ascii_uppercase) {
            return None;
        }
        if name == wanted {
            return before.get(start..);
        }
        rest = before.get(..start)?;
    }
}

pub(crate) enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    List(Vec<Value<'a>>),
    Dictionary(Vec<(&'a [u8], Value<'a>)>),
}

impl<'a> Value<'a> {
    pub(crate) fn read(data: &'a [u8], depth: usize) -> Option<(Value<'a>, &'a [u8])> {
        if depth > BENCODE_DEPTH {
            return None;
        }
        let number = |slice: &'a [u8], end: u8| {
            let at = slice.iter().take(21).position(|byte| *byte == end)?;
            let digits = std::str::from_utf8(slice.get(..at)?).ok()?;
            Some((digits.parse::<u64>().ok()?, slice.get(at + 1..)?))
        };
        match data.split_first()? {
            (b'i', rest) => number(rest, b'e').map(|(value, after)| (Value::Number(value), after)),
            (kind @ (b'l' | b'd'), mut rest) => {
                let (mut list, mut pairs) = (Vec::new(), Vec::new());
                while *rest.first()? != b'e' {
                    let (value, after) = Value::read(rest, depth + 1)?;
                    rest = after;
                    if *kind == b'l' {
                        list.push(value);
                    } else {
                        let (of, after) = Value::read(rest, depth + 1)?;
                        rest = after;
                        pairs.push((value.bytes()?, of));
                    }
                }
                let value = if *kind == b'l' {
                    Value::List(list)
                } else {
                    Value::Dictionary(pairs)
                };
                Some((value, rest.get(1..)?))
            }
            _ => {
                let (length, rest) = number(data, b':')?;
                let length = usize::try_from(length).ok().filter(|n| *n <= rest.len())?;
                let (bytes, after) = rest.split_at(length);
                Some((Value::Bytes(bytes), after))
            }
        }
    }

    fn get(&self, name: &str) -> Option<&Value<'a>> {
        let Value::Dictionary(pairs) = self else {
            return None;
        };
        pairs
            .iter()
            .find(|(key, _)| *key == name.as_bytes())
            .map(|(_, value)| value)
    }

    fn number(&self) -> Option<u64> {
        if let Value::Number(n) = self {
            Some(*n)
        } else {
            None
        }
    }

    fn bytes(&self) -> Option<&'a [u8]> {
        if let Value::Bytes(bytes) = self {
            Some(bytes)
        } else {
            None
        }
    }

    fn text(&self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    fn list(&self) -> Option<&[Value<'a>]> {
        if let Value::List(list) = self {
            Some(list)
        } else {
            None
        }
    }
}

/// Build a synthetic legacy downloader stub containing `PSER` + `IKOC` blocks for offline tests.
#[cfg(any(test, feature = "fixtures"))]
pub fn build_test_stub(
    files: &[(&[&str], &[u8])],
    server: &str,
    cookie: &str,
    piece_size: usize,
) -> Vec<u8> {
    let bstr = |value: &str| format!("{}:{value}", value.len());
    let all: Vec<u8> = files.iter().flat_map(|f| f.1).copied().collect();
    let mut torrent = format!(
        "d{}{}{}d{}l",
        bstr("direct download"),
        bstr(server),
        bstr("info"),
        bstr("files")
    );
    for (path, content) in files {
        let encoded_path: String = path.iter().map(|part| bstr(part)).collect();
        torrent += &format!(
            "d{}i{}e{}l{encoded_path}ee",
            bstr("length"),
            content.len(),
            bstr("path")
        );
    }
    torrent += &format!("e{}i{piece_size}e{}", bstr("piece length"), bstr("pieces"));
    let hashes: Vec<u8> = all
        .chunks(piece_size)
        .flat_map(|piece| Sha1::digest(piece).to_vec())
        .collect();
    let mut torrent = torrent.into_bytes();
    torrent.extend(format!("{}:", hashes.len()).bytes());
    torrent.extend(hashes);
    torrent.extend(format!("e{}i1ee", bstr("use pieces")).bytes());

    let mut stub = b"MZ code".to_vec();
    for (tag, payload) in [
        (b"PSER", torrent.as_slice()),
        (b"IKOC", cookie.as_bytes()),
        (b"EDOM", b"1234"),
    ] {
        stub.extend(payload);
        stub.extend(tag);
        stub.extend((-(payload.len() as i32)).to_le_bytes());
    }
    stub
}
