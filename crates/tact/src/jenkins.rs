// SPDX-License-Identifier: GPL-3.0-or-later
//! Bob Jenkins' public-domain `hashlittle2` (lookup3), used to checksum
//! local CASC index headers and object headers.

/// Returns `(primary, secondary)` lookup3 hashes of `data` seeded with `(primary, secondary)`.
pub(crate) fn hash2(data: &[u8], primary: u32, secondary: u32) -> (u32, u32) {
    let start = 0xDEAD_BEEF_u32
        .wrapping_add(data.len() as u32)
        .wrapping_add(primary);
    let (mut a, mut b, mut c) = (start, start, start.wrapping_add(secondary));

    let mut rest = data;
    while rest.len() > 12 {
        let Some((block, next)) = rest.split_at_checked(12) else {
            break;
        };
        add(block, &mut a, &mut b, &mut c);
        rest = next;

        (a, c) = (a.wrapping_sub(c) ^ c.rotate_left(4), c.wrapping_add(b));
        (b, a) = (b.wrapping_sub(a) ^ a.rotate_left(6), a.wrapping_add(c));
        (c, b) = (c.wrapping_sub(b) ^ b.rotate_left(8), b.wrapping_add(a));
        (a, c) = (a.wrapping_sub(c) ^ c.rotate_left(16), c.wrapping_add(b));
        (b, a) = (b.wrapping_sub(a) ^ a.rotate_left(19), a.wrapping_add(c));
        (c, b) = (c.wrapping_sub(b) ^ b.rotate_left(4), b.wrapping_add(a));
    }
    if rest.is_empty() {
        return (c, b);
    }
    let mut last = [0u8; 12];
    if let Some(dst) = last.get_mut(..rest.len()) {
        dst.copy_from_slice(rest);
    }
    add(&last, &mut a, &mut b, &mut c);

    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    c = (c ^ b).wrapping_sub(b.rotate_left(24));
    (c, b)
}

/// Returns the primary lookup3 hash of `data` with `seed`.
pub(crate) fn hash(data: &[u8], seed: u32) -> u32 {
    hash2(data, seed, 0).0
}

fn read_le_u32(block: &[u8], offset: usize) -> u32 {
    match block.get(offset..offset + 4) {
        Some(&[b0, b1, b2, b3]) => u32::from_le_bytes([b0, b1, b2, b3]),
        _ => 0,
    }
}

fn add(block: &[u8], a: &mut u32, b: &mut u32, c: &mut u32) {
    *a = a.wrapping_add(read_le_u32(block, 0));
    *b = b.wrapping_add(read_le_u32(block, 4));
    *c = c.wrapping_add(read_le_u32(block, 8));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_published_lookup3_vectors() {
        let text = b"Four score and seven years ago";
        assert_eq!(hash2(b"", 0, 0), (0xDEAD_BEEF, 0xDEAD_BEEF));
        assert_eq!(hash2(b"", 0, 0xDEAD_BEEF), (0xBD5B_7DDE, 0xDEAD_BEEF));
        assert_eq!(
            hash2(b"", 0xDEAD_BEEF, 0xDEAD_BEEF),
            (0x9C09_3CCD, 0xBD5B_7DDE)
        );
        assert_eq!(hash2(text, 0, 0), (0x1777_0551, 0xCE72_26E6));
        assert_eq!(hash2(text, 1, 0), (0xCD62_8161, 0x6CBE_A4B3));
    }
}
