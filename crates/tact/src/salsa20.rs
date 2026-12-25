// SPDX-License-Identifier: GPL-3.0-or-later
//! Salsa20 stream cipher (128-bit key) per D. J. Bernstein's specification,
//! used for encrypted BLTE chunks when a public key ring provides the key.

/// "expand 16-byte k" constants for 16-byte keys.
const TAU: [u32; 4] = [0x6170_7865, 0x3120_646e, 0x7962_2d36, 0x6b20_6574];

fn quarter(y: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    y[b] ^= y[a].wrapping_add(y[d]).rotate_left(7);
    y[c] ^= y[b].wrapping_add(y[a]).rotate_left(9);
    y[d] ^= y[c].wrapping_add(y[b]).rotate_left(13);
    y[a] ^= y[d].wrapping_add(y[c]).rotate_left(18);
}

fn core(input: &[u32; 16]) -> [u32; 16] {
    let mut x = *input;
    for _ in 0..10 {
        // Columns.
        quarter(&mut x, 0, 4, 8, 12);
        quarter(&mut x, 5, 9, 13, 1);
        quarter(&mut x, 10, 14, 2, 6);
        quarter(&mut x, 15, 3, 7, 11);
        // Rows.
        quarter(&mut x, 0, 1, 2, 3);
        quarter(&mut x, 5, 6, 7, 4);
        quarter(&mut x, 10, 11, 8, 9);
        quarter(&mut x, 15, 12, 13, 14);
    }
    std::array::from_fn(|i| x[i].wrapping_add(input[i]))
}

fn le_u32(bytes: &[u8], offset: usize) -> u32 {
    match bytes.get(offset..offset + 4) {
        Some(&[b0, b1, b2, b3]) => u32::from_le_bytes([b0, b1, b2, b3]),
        _ => 0,
    }
}

/// XORs `data` in place with the Salsa20 keystream for `key` and `nonce`.
pub(crate) fn apply(key: &[u8; 16], nonce: &[u8; 8], data: &mut [u8]) {
    let mut state = [0u32; 16];
    state[0] = TAU[0];
    state[5] = TAU[1];
    state[10] = TAU[2];
    state[15] = TAU[3];
    for i in 0..4 {
        let word = le_u32(key, i * 4);
        state[1 + i] = word;
        state[11 + i] = word;
    }
    state[6] = le_u32(nonce, 0);
    state[7] = le_u32(nonce, 4);

    for (block, chunk) in data.chunks_mut(64).enumerate() {
        let counter = block as u64;
        state[8] = counter as u32;
        state[9] = (counter >> 32) as u32;
        let stream = core(&state);
        for (i, byte) in chunk.iter_mut().enumerate() {
            let bytes = stream[i / 4].to_le_bytes();
            *byte ^= bytes[i % 4];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_estream_test_vector() {
        let mut key = [0u8; 16];
        key[0] = 0x80;
        let mut stream = [0u8; 64];
        apply(&key, &[0; 8], &mut stream);
        let expected = "4dfa5e481da23ea09a31022050859936da52fcee218005164f267cb65f5cfd7f\
                        2b4f97e0ff16924a52df269515110a07f9e460bc65ef95da58f740b7d1dbb0aa";
        assert_eq!(hex::encode(stream), expected);
    }

    #[test]
    fn round_trips_multi_block_payload() {
        let key = [7u8; 16];
        let nonce = [3u8; 8];
        let plain: Vec<u8> = (0..200u8).collect();
        let mut data = plain.clone();
        apply(&key, &nonce, &mut data);
        assert_ne!(data, plain);
        apply(&key, &nonce, &mut data);
        assert_eq!(data, plain);
    }
}
