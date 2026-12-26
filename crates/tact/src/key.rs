// SPDX-License-Identifier: GPL-3.0-or-later
//! 16-byte MD5 keys: content keys (MD5 of a file's bytes) and encoding keys
//! (name of the BLTE container that stores it).

use std::fmt;
use std::io::{self, Read};
use std::str::FromStr;

use md5::{Digest, Md5};

use crate::{Error, Result};

/// A 16-byte MD5 key. Its `Display` form is 32 lower-case hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Key(pub [u8; 16]);

impl Key {
    /// Computes the MD5 digest of `bytes`.
    pub fn md5(bytes: &[u8]) -> Self {
        let digest = Md5::digest(bytes);
        let mut key = [0u8; 16];
        key.copy_from_slice(&digest);
        Self(key)
    }

    /// Computes the MD5 digest of everything read from `reader`.
    pub fn md5_of(reader: &mut impl Read) -> io::Result<Self> {
        let mut digest = Md5::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if let Some(chunk) = buffer.get(..count) {
                        digest.update(chunk);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let mut key = [0u8; 16];
        key.copy_from_slice(&digest.finalize());
        Ok(Self(key))
    }

    /// Parses exactly 32 ASCII hex digits (either case).
    pub fn from_hex(text: &str) -> Option<Self> {
        if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut key = [0u8; 16];
        hex::decode_to_slice(text, &mut key).ok()?;
        Some(Self(key))
    }

    /// Like [`Key::from_hex`], returning a typed format error naming `what`.
    pub fn parse(text: &str, what: &'static str) -> Result<Self> {
        Self::from_hex(text)
            .ok_or_else(|| Error::format(what, format!("`{text}` is not a 32-digit hex hash")))
    }

    /// Constructs a key from a slice, returning an error if `bytes.len() != 16`.
    pub fn try_from_slice(bytes: &[u8], what: &'static str) -> Result<Self> {
        let array: [u8; 16] = bytes.try_into().map_err(|_| {
            Error::format(what, format!("expected 16-byte key, got {}", bytes.len()))
        })?;
        Ok(Self(array))
    }

    /// Returns the 32 lower-case hex digit representation.
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Returns the CDN sharded path segment `<b0>/<b1>/<hex>` (e.g. `dd/5e/dd5e...`).
    pub fn cdn_subpath(&self) -> String {
        format!("{:02x}/{:02x}/{}", self.0[0], self.0[1], self.to_hex())
    }

    /// Fails with [`Error::Integrity`] unless `bytes` hash to this key.
    pub fn verify(&self, what: impl Into<String>, bytes: &[u8]) -> Result<()> {
        let actual = Self::md5(bytes);
        if actual == *self {
            Ok(())
        } else {
            Err(Error::Integrity {
                what: what.into(),
                expected: self.to_hex(),
                actual: actual.to_hex(),
            })
        }
    }
}

impl AsRef<[u8; 16]> for Key {
    fn as_ref(&self) -> &[u8; 16] {
        &self.0
    }
}

impl FromStr for Key {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s, "hex key")
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_hex() {
        let key = Key::from_hex("DD5E630E7A6AD6466075EB1C50E283AF").unwrap();
        assert_eq!(key.to_string(), "dd5e630e7a6ad6466075eb1c50e283af");
        assert_eq!(key.cdn_subpath(), "dd/5e/dd5e630e7a6ad6466075eb1c50e283af");
        assert_eq!(
            "dd5e630e7a6ad6466075eb1c50e283af".parse::<Key>().unwrap(),
            key
        );
    }

    #[test]
    fn rejects_invalid_hex() {
        for bad in [
            "",
            "dd5e",
            "../../../../etc/passwd/xxxxxxxxx",
            "+d5e630e7a6ad6466075eb1c50e283af",
            "dd5e630e7a6ad6466075eb1c50e283afa",
            "dd5e630e7a6ad6466075eb1c50e283ag",
        ] {
            assert!(Key::from_hex(bad).is_none(), "{bad:?}");
            assert!(Key::parse(bad, "test").is_err(), "{bad:?}");
        }
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(
            Key::md5(b"").to_string(),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
        let mut cursor = std::io::Cursor::new(b"hello world");
        let streamed = Key::md5_of(&mut cursor).unwrap();
        assert_eq!(streamed, Key::md5(b"hello world"));
        streamed.verify("hello", b"hello world").unwrap();
        assert!(matches!(
            streamed.verify("hello", b"hello worl!"),
            Err(Error::Integrity { .. })
        ));
    }
}
