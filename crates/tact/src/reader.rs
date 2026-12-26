// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounds-checked big-endian byte cursor for untrusted binary protocol data.

use crate::key::Key;
use crate::{Error, Result};

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, pos: 0, what }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|&end| end <= self.data.len())
            .ok_or_else(|| {
                Error::format(
                    self.what,
                    format!(
                        "truncated: needs {len} bytes at offset {}, {} left",
                        self.pos,
                        self.remaining()
                    ),
                )
            })?;
        let bytes = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| Error::format(self.what, format!("truncated at offset {}", self.pos)))?;
        self.pos = end;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.take(1)?
            .first()
            .copied()
            .ok_or_else(|| Error::format(self.what, "unexpected EOF reading u8"))
    }

    /// Reads an unsigned big-endian integer of `N` bytes (`N <= 8`).
    pub fn be<const N: usize>(&mut self) -> Result<u64> {
        Ok(self
            .take(N)?
            .iter()
            .fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(self.be::<2>()? as u16)
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(self.be::<4>()? as u32)
    }

    pub fn key(&mut self) -> Result<Key> {
        Key::try_from_slice(self.take(16)?, self.what)
    }

    /// Reads a NUL-terminated byte slice; consumes the terminator without returning it.
    pub fn c_str(&mut self) -> Result<&'a [u8]> {
        let rest = self.rest();
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| Error::format(self.what, "unterminated string"))?;
        let bytes = self.take(len)?;
        self.pos = self.pos.saturating_add(1);
        Ok(bytes)
    }
}
