// SPDX-License-Identifier: GPL-3.0-or-later
//! Diablo II MPQ CD-key and owner encryption.
//!
//! Encrypts a CD key or owner name into the 72-byte blob Diablo II stores
//! inside `d2data.mpq` and `d2char.mpq` (SHA-0 with little-endian words and
//! arithmetic right rotations + IDEA block cipher).

/// Maximum length in bytes of plaintext accepted by [`encrypted`].
pub const LONGEST: usize = 63;

const BLOCK: usize = 64;

/// MSVC-compatible LCG used by Diablo II to derive key material.
struct Random(u32);

impl Random {
    fn next(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
        (self.0 >> 16) as u8
    }
}

type State = [u32; 5];

const START: State = [
    0x6745_2301,
    0xefcd_ab89,
    0x98ba_dcfe,
    0x1032_5476,
    0xc3d2_e1f0,
];

/// SHA-0 compression of one 64-byte block using little-endian words and
/// sign-extending right shifts (matching Diablo II's implementation).
fn digest(state: State, block: &[u8; BLOCK]) -> State {
    let rotate = |word: u32, by: u32| (word << by) | ((word as i32) >> (32 - by)) as u32;
    let mut words = [0u32; 80];
    for (word, chunk) in words.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for t in 16..80 {
        words[t] = words[t - 3] ^ words[t - 8] ^ words[t - 14] ^ words[t - 16];
    }
    let [mut a, mut b, mut c, mut d, mut e] = state;
    for (t, word) in words.iter().enumerate() {
        let (mixed, constant) = match t / 20 {
            0 => ((b & c) | (!b & d), 0x5a82_7999),
            1 => (b ^ c ^ d, 0x6ed9_eba1),
            2 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
            _ => (b ^ c ^ d, 0xca62_c1d6u32),
        };
        let sum = [mixed, *word, e, constant]
            .into_iter()
            .fold(rotate(a, 5), u32::wrapping_add);
        (a, b, c, d, e) = (sum, a, rotate(b, 30), c, d);
    }
    let after = [a, b, c, d, e];
    std::array::from_fn(|at| state[at].wrapping_add(after[at]))
}

fn state_bytes(state: State) -> [u8; 20] {
    std::array::from_fn(|at| state[at / 4].to_le_bytes()[at % 4])
}

/// Derive the 52 16-bit IDEA encryption subkeys from a 16-byte key.
fn subkeys(key: &[u8; 16]) -> [u16; 52] {
    let word = |pair: &[u8]| u128::from(u16::from_le_bytes([pair[0], pair[1]]));
    let mut whole = key
        .chunks_exact(2)
        .fold(0u128, |acc, pair| (acc << 16) | word(pair));
    std::array::from_fn(|at| {
        if at > 0 && at % 8 == 0 {
            whole = whole.rotate_left(25);
        }
        (whole >> (112 - 16 * (at % 8))) as u16
    })
}

/// IDEA multiplication modulo 65537 (where 0 represents 65536).
fn idea_mul(a: u16, b: u16) -> u16 {
    let whole = |x: u16| if x == 0 { 0x1_0000 } else { u64::from(x) };
    (whole(a) * whole(b) % 0x1_0001) as u16
}

fn idea_encrypt_block(keys: &[u16; 52], block: &mut [u8]) {
    let mut x: [u16; 4] =
        std::array::from_fn(|at| u16::from_le_bytes([block[2 * at], block[2 * at + 1]]));
    let (rounds, last) = keys.split_at(48);
    for key in rounds.chunks_exact(6) {
        x = [
            idea_mul(x[0], key[0]),
            x[1].wrapping_add(key[1]),
            x[2].wrapping_add(key[2]),
            idea_mul(x[3], key[3]),
        ];
        let first = idea_mul(x[0] ^ x[2], key[4]);
        let second = idea_mul((x[1] ^ x[3]).wrapping_add(first), key[5]);
        let first = first.wrapping_add(second);
        x = [x[0] ^ second, x[2] ^ second, x[1] ^ first, x[3] ^ first];
    }
    x = [
        idea_mul(x[0], last[0]),
        x[2].wrapping_add(last[1]),
        x[1].wrapping_add(last[2]),
        idea_mul(x[3], last[3]),
    ];
    for (pair, word) in block.chunks_exact_mut(2).zip(x) {
        pair.copy_from_slice(&word.to_le_bytes());
    }
}

/// Encrypt printable ASCII `text` (1..=[`LONGEST`] bytes) into Diablo II's
/// 72-byte MPQ key/owner payload. Returns `None` if `text` is empty, longer
/// than [`LONGEST`], or contains non-printable/non-ASCII bytes.
pub fn encrypted(text: &str) -> Option<[u8; BLOCK + 8]> {
    if text.is_empty() || text.len() > LONGEST || !text.bytes().all(|c| (b' '..=b'~').contains(&c))
    {
        return None;
    }
    let mut random = Random(0x150b);
    let mut password = [0u8; 20];
    for byte in &mut password[..19] {
        *byte = std::iter::repeat_with(|| random.next()).find(|b| *b != 0)?;
    }
    let mask = state_bytes(digest(START, &std::array::from_fn(|at| password[at % 19])));
    let mut random = Random(0x4fa7);
    let material: [u8; 112] = std::array::from_fn(|at| random.next() ^ mask[at % 20]);
    let key_chunk: &[u8; 16] = material.first_chunk()?;
    let keys = subkeys(key_chunk);
    let state_chunk: &[u8; BLOCK] = material.get(48..)?.first_chunk()?;
    let state = digest(START, state_chunk);

    let mut plain = [0u8; BLOCK];
    plain[..text.len()].copy_from_slice(text.as_bytes());
    let stream = state_bytes(state);
    let mut out = [0u8; BLOCK + 8];
    for (at, byte) in plain.iter().enumerate() {
        out[at] = byte.wrapping_add(stream[(BLOCK - 1 - at) % 20]);
    }
    for part in out[..BLOCK].chunks_exact_mut(8) {
        idea_encrypt_block(&keys, part);
    }
    out[BLOCK..BLOCK + 4].copy_from_slice(&state_bytes(digest(state, &plain))[..4]);
    out[BLOCK + 5] = u8::try_from(text.len() + 1).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_known_diablo_ii_key_vector() {
        let expected = "a32f90f7de182a1625b60e758f1a1243677fffb0db59d80b14066f2e41e243f5\
                        527fb680e100c08468d562384ce8c5396f8397026095151acab9d764b3751877\
                        13a1d16b001b0000";
        let made = encrypted("FAUSSECLEFAUSSECLEFAUSSECL").expect("encrypt vector");
        assert_eq!(hex::encode(made), expected);
        assert!(encrypted("").is_none());
        assert!(encrypted("Zoë").is_none());
        assert!(encrypted(&"x".repeat(LONGEST)).is_some());
        assert!(encrypted(&"x".repeat(LONGEST + 1)).is_none());
    }
}
