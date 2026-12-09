//! Build minimal valid CHD v5 images in memory for deterministic offline tests.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::map::{COMP_TYPE_0, crc16_ccitt_update};
use super::{CD_FRAME_SIZE, CD_RAW_SECTOR, CHD_MAGIC, SECTOR, TrackKind, V5_HEADER_LEN};

/// Build an uncompressed or `cdzl`/`cdzs`-compressed CHD v5 CD image from
/// cooked 2048-byte sectors and optional metadata entries `(tag, payload)`.
pub fn build_cd_chd(
    sectors: &[[u8; SECTOR]],
    mode: TrackKind,
    codec: [u8; 4],
    metadata: &[([u8; 4], &[u8])],
) -> Vec<u8> {
    let frames_per_hunk = 8usize;
    let hunk_bytes = (frames_per_hunk * CD_FRAME_SIZE) as u32;
    let unit_bytes = CD_FRAME_SIZE as u32;
    let total_frames = sectors.len().max(1);
    let logical_bytes = (total_frames * CD_FRAME_SIZE) as u64;
    let total_hunks = total_frames.div_ceil(frames_per_hunk);

    let mut hunk_payloads: Vec<Vec<u8>> = Vec::with_capacity(total_hunks);
    for h in 0..total_hunks {
        let mut raw_sectors = vec![0u8; frames_per_hunk * CD_RAW_SECTOR];
        for f in 0..frames_per_hunk {
            let idx = h * frames_per_hunk + f;
            if let Some(sec) = sectors.get(idx) {
                let base = f * CD_RAW_SECTOR;
                let off = mode.data_offset();
                if matches!(mode, TrackKind::Mode1Raw | TrackKind::Mode2Raw) {
                    raw_sectors[base] = 0x00;
                    raw_sectors[base + 1..base + 11].fill(0xff);
                    raw_sectors[base + 11] = 0x00;
                    raw_sectors[base + 15] = if mode == TrackKind::Mode1Raw { 1 } else { 2 };
                }
                raw_sectors[base + off..base + off + SECTOR].copy_from_slice(sec);
            }
        }
        if codec == [0; 4] {
            let mut hunk = vec![0u8; hunk_bytes as usize];
            for f in 0..frames_per_hunk {
                hunk[f * CD_FRAME_SIZE..f * CD_FRAME_SIZE + CD_RAW_SECTOR]
                    .copy_from_slice(&raw_sectors[f * CD_RAW_SECTOR..(f + 1) * CD_RAW_SECTOR]);
            }
            hunk_payloads.push(hunk);
        } else if &codec == b"cdzl" {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
            let _ = enc.write_all(&raw_sectors);
            let comp_base = enc.finish().unwrap_or_default();
            let mut sub_enc = DeflateEncoder::new(Vec::new(), Compression::fast());
            let _ = sub_enc.write_all(&vec![0u8; frames_per_hunk * 96]);
            let comp_sub = sub_enc.finish().unwrap_or_default();

            let mut hunk = Vec::new();
            hunk.push(0u8);
            hunk.extend_from_slice(&(comp_base.len() as u16).to_be_bytes());
            hunk.extend_from_slice(&comp_base);
            hunk.extend_from_slice(&comp_sub);
            hunk_payloads.push(hunk);
        } else if &codec == b"cdzs" {
            let comp_base = zstd::stream::encode_all(raw_sectors.as_slice(), 1).unwrap_or_default();
            let comp_sub = zstd::stream::encode_all(vec![0u8; frames_per_hunk * 96].as_slice(), 1)
                .unwrap_or_default();
            let mut hunk = Vec::new();
            hunk.push(0u8);
            hunk.extend_from_slice(&(comp_base.len() as u16).to_be_bytes());
            hunk.extend_from_slice(&comp_base);
            hunk.extend_from_slice(&comp_sub);
            hunk_payloads.push(hunk);
        } else {
            panic!("unsupported test codec");
        }
    }

    assemble_v5(
        logical_bytes,
        hunk_bytes,
        unit_bytes,
        codec,
        &hunk_payloads,
        metadata,
    )
}

/// Build a DVD CHD v5 image (2048-byte units) compressed with `zlib` or `zstd`.
pub fn build_dvd_chd(
    sectors: &[[u8; SECTOR]],
    codec: [u8; 4],
    metadata: &[([u8; 4], &[u8])],
) -> Vec<u8> {
    let sectors_per_hunk = 4usize;
    let hunk_bytes = (sectors_per_hunk * SECTOR) as u32;
    let unit_bytes = SECTOR as u32;
    let total_sectors = sectors.len().max(1);
    let logical_bytes = (total_sectors * SECTOR) as u64;
    let total_hunks = total_sectors.div_ceil(sectors_per_hunk);

    let mut hunk_payloads = Vec::with_capacity(total_hunks);
    for h in 0..total_hunks {
        let mut raw = vec![0u8; hunk_bytes as usize];
        for s in 0..sectors_per_hunk {
            if let Some(sec) = sectors.get(h * sectors_per_hunk + s) {
                raw[s * SECTOR..(s + 1) * SECTOR].copy_from_slice(sec);
            }
        }
        let payload = match &codec {
            b"zlib" => {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                let _ = enc.write_all(&raw);
                enc.finish().unwrap_or_default()
            }
            b"zstd" => zstd::stream::encode_all(raw.as_slice(), 1).unwrap_or_default(),
            [0, 0, 0, 0] => raw,
            _ => panic!("unsupported dvd test codec"),
        };
        hunk_payloads.push(payload);
    }

    assemble_v5(
        logical_bytes,
        hunk_bytes,
        unit_bytes,
        codec,
        &hunk_payloads,
        metadata,
    )
}

fn assemble_v5(
    logical_bytes: u64,
    hunk_bytes: u32,
    unit_bytes: u32,
    codec: [u8; 4],
    hunk_payloads: &[Vec<u8>],
    metadata: &[([u8; 4], &[u8])],
) -> Vec<u8> {
    let compressed = codec != [0; 4];
    let mut out = vec![0u8; V5_HEADER_LEN as usize];

    let meta_offset = if metadata.is_empty() {
        0u64
    } else {
        out.len() as u64
    };
    for (i, (tag, data)) in metadata.iter().enumerate() {
        let next = if i + 1 < metadata.len() {
            (out.len() + 16 + data.len()) as u64
        } else {
            0u64
        };
        out.extend_from_slice(tag);
        out.push(0);
        let len = data.len();
        out.push(((len >> 16) & 0xff) as u8);
        out.push(((len >> 8) & 0xff) as u8);
        out.push((len & 0xff) as u8);
        out.extend_from_slice(&next.to_be_bytes());
        out.extend_from_slice(data);
    }

    let map_offset;
    if !compressed {
        let map_len = hunk_payloads.len() * 4;
        map_offset = out.len() as u64;
        out.resize(out.len() + map_len, 0);
        let rem = out.len() % hunk_bytes as usize;
        if rem != 0 {
            out.resize(out.len() + (hunk_bytes as usize - rem), 0);
        }
        for (i, payload) in hunk_payloads.iter().enumerate() {
            let block = (out.len() / hunk_bytes as usize) as u32;
            let at = map_offset as usize + i * 4;
            out[at..at + 4].copy_from_slice(&block.to_be_bytes());
            out.extend_from_slice(payload);
        }
    } else {
        let first_offs = out.len() as u64;
        for payload in hunk_payloads {
            out.extend_from_slice(payload);
        }
        map_offset = out.len() as u64;
        let length_bits = 16u8;
        let mut bw = BitWriter::default();
        bw.write(1, 4);
        bw.write(1, 4);
        bw.write(1, 4);
        bw.write(1, 4);
        for _ in 2..16 {
            bw.write(0, 4);
        }
        for _ in 0..hunk_payloads.len() {
            bw.write(0, 1);
        }
        let mut crc = 0xffffu16;
        let mut cur_offs = first_offs;
        for payload in hunk_payloads {
            let len = payload.len() as u32;
            bw.write(len, length_bits);
            bw.write(0, 16);
            let mut raw = [0u8; 12];
            raw[0] = COMP_TYPE_0;
            raw[1] = ((len >> 16) & 0xff) as u8;
            raw[2] = ((len >> 8) & 0xff) as u8;
            raw[3] = (len & 0xff) as u8;
            raw[4] = ((cur_offs >> 40) & 0xff) as u8;
            raw[5] = ((cur_offs >> 32) & 0xff) as u8;
            raw[6] = ((cur_offs >> 24) & 0xff) as u8;
            raw[7] = ((cur_offs >> 16) & 0xff) as u8;
            raw[8] = ((cur_offs >> 8) & 0xff) as u8;
            raw[9] = (cur_offs & 0xff) as u8;
            crc = crc16_ccitt_update(crc, &raw);
            cur_offs += u64::from(len);
        }
        let map_blob = bw.finish();
        out.extend_from_slice(&(map_blob.len() as u32).to_be_bytes());
        let fo = first_offs.to_be_bytes();
        out.extend_from_slice(&fo[2..8]);
        out.extend_from_slice(&crc.to_be_bytes());
        out.push(length_bits);
        out.push(0);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&map_blob);
    }

    out[0..8].copy_from_slice(CHD_MAGIC);
    out[8..12].copy_from_slice(&V5_HEADER_LEN.to_be_bytes());
    out[12..16].copy_from_slice(&5u32.to_be_bytes());
    out[16..20].copy_from_slice(&codec);
    out[32..40].copy_from_slice(&logical_bytes.to_be_bytes());
    out[40..48].copy_from_slice(&map_offset.to_be_bytes());
    out[48..56].copy_from_slice(&meta_offset.to_be_bytes());
    out[56..60].copy_from_slice(&hunk_bytes.to_be_bytes());
    out[60..64].copy_from_slice(&unit_bytes.to_be_bytes());
    out
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    used: u8,
}

impl BitWriter {
    fn write(&mut self, val: u32, n: u8) {
        for shift in (0..n).rev() {
            let bit = ((val >> shift) & 1) as u8;
            self.cur = (self.cur << 1) | bit;
            self.used += 1;
            if self.used == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.used = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.used > 0 {
            self.cur <<= 8 - self.used;
            self.bytes.push(self.cur);
        }
        self.bytes
    }
}
