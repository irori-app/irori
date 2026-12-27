use std::io::Write as _;

use super::builder::{build_cd_chd, build_dvd_chd};
use super::codecs::decompress_raw_lzma;
use super::*;

#[test]
fn reads_compressed_cd_and_dvd_chd_v5_images() {
    let dir = tempfile::tempdir().unwrap();
    let mut sectors = vec![[0u8; SECTOR]; 20];
    sectors[0][..16].copy_from_slice(b"SEGA SEGASATURN ");
    sectors[16][0] = 1;
    sectors[16][1..6].copy_from_slice(b"CD001");

    let meta = b"TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:20 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0";
    for codec in [*b"cdzl", *b"cdzs", [0; 4]] {
        let path = dir.path().join(format!("saturn_{:?}.chd", codec));
        std::fs::write(
            &path,
            build_cd_chd(&sectors, TrackKind::Mode1Raw, codec, &[(*b"CHT2", meta)]),
        )
        .unwrap();
        let mut disc = ChdDisc::open(&path).unwrap();
        assert!(!disc.is_gdrom());
        assert_eq!(&disc.sector(0).unwrap()[..16], b"SEGA SEGASATURN ");
        assert_eq!(&disc.sector(16).unwrap()[1..6], b"CD001");
    }

    for codec in [*b"zlib", *b"zstd", [0; 4]] {
        let path = dir.path().join(format!("dvd_{:?}.chd", codec));
        std::fs::write(&path, build_dvd_chd(&sectors, codec, &[(*b"DVD ", b"")])).unwrap();
        let mut disc = ChdDisc::open(&path).unwrap();
        assert!(disc.is_dvd());
        assert_eq!(&disc.sector(16).unwrap()[1..6], b"CD001");
    }
}

#[test]
fn decompresses_raw_lzma_hunk_payloads() {
    let mut raw = vec![0u8; 4 * SECTOR];
    raw[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    let mut opts = xz2::stream::LzmaOptions::new_preset(1).unwrap();
    opts.dict_size(4096);
    let stream = xz2::stream::Stream::new_lzma_encoder(&opts).unwrap();
    let mut encoder = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
    encoder.write_all(&raw).unwrap();
    let full_lzma = encoder.finish().unwrap();
    let raw_stream = &full_lzma[13..];
    let decoded = decompress_raw_lzma(raw_stream, raw.len()).unwrap();
    assert_eq!(decoded, raw);
    assert!(decompress_raw_lzma(raw_stream, raw.len() - 1).is_err());
    assert!(decompress_raw_lzma(raw_stream, raw.len() + 1).is_err());
    assert!(decompress_raw_lzma(&raw_stream[..raw_stream.len() / 2], raw.len()).is_err());
}

#[test]
fn skips_leading_audio_track_and_respects_cd_track_padding() {
    let dir = tempfile::tempdir().unwrap();
    let mut sectors = vec![[0u8; SECTOR]; 12];
    sectors[9][0x20..0x37].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let t1 = b"TRACK:1 TYPE:AUDIO SUBTYPE:NONE FRAMES:5 PAD:0 PREGAP:0 PGTYPE:VAUDIO PGSUB:NONE POSTGAP:0\0";
    let t2 = b"TRACK:2 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:4 PAD:0 PREGAP:0 PGTYPE:VMODE1 PGSUB:NONE POSTGAP:0\0";
    let path = dir.path().join("pce.chd");
    std::fs::write(
        &path,
        build_cd_chd(
            &sectors,
            TrackKind::Mode1Raw,
            *b"cdzl",
            &[(*b"CHT2", t1), (*b"CHT2", t2)],
        ),
    )
    .unwrap();
    let mut disc = ChdDisc::open(&path).unwrap();
    let sec1 = disc.sector(1).unwrap();
    assert_eq!(&sec1[0x20..0x37], b"PC Engine CD-ROM SYSTEM");
}

#[test]
fn recognizes_gdrom_metadata_without_decompressing_hunks() {
    let dir = tempfile::tempdir().unwrap();
    let sectors = vec![[0u8; SECTOR]; 4];
    let meta = b"TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:4 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0";
    let path = dir.path().join("dc.chd");
    std::fs::write(
        &path,
        build_cd_chd(&sectors, TrackKind::Mode1Raw, *b"cdzl", &[(*b"CHGD", meta)]),
    )
    .unwrap();
    assert!(ChdDisc::is_gdrom_quick(&path));
    let disc = ChdDisc::open(&path).unwrap();
    assert!(disc.is_gdrom());
}

#[test]
fn refuses_truncated_and_corrupt_chds_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let sectors = vec![[0u8; SECTOR]; 4];
    let full = build_dvd_chd(&sectors, *b"zlib", &[]);
    for len in [0, 8, 64, 123, full.len() - 1] {
        let path = dir.path().join(format!("trunc_{len}.chd"));
        std::fs::write(&path, &full[..len]).unwrap();
        assert!(ChdDisc::open(&path).is_err());
    }
}
