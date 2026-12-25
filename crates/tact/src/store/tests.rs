// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests for the cross-platform local CASC store.

use std::fs;

use super::format::Extent;
use super::io::write_at;
use super::*;
use crate::fixtures::blte_encode;

fn sample_object(seed: u32, size: usize) -> (Key, Vec<u8>) {
    let mut plain = Vec::with_capacity(size);
    let mut state = seed;
    while plain.len() < size {
        state = crate::jenkins::hash(&state.to_le_bytes(), seed);
        plain.extend_from_slice(&state.to_le_bytes());
    }
    let blte_bytes = blte_encode(&plain);
    (blte::encoding_key(&blte_bytes).unwrap(), blte_bytes)
}

#[test]
fn stores_flushes_reopens_and_verifies_objects() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let objects: Vec<_> = (0..64)
        .map(|n| sample_object(n, 120 + n as usize * 11))
        .collect();
    for (key, blte_bytes) in &objects {
        assert!(!store.contains(key));
        store.write(key, blte_bytes).unwrap();
        assert_eq!(store.read(key).unwrap(), *blte_bytes);
    }
    store.flush().unwrap();
    let used = store.used_bytes();
    drop(store);

    let reopened = Store::open(dir.path()).unwrap();
    assert_eq!(reopened.used_bytes(), used);
    for (key, blte_bytes) in &objects {
        assert_eq!(reopened.size_of(key), Some(blte_bytes.len() as u32));
        assert_eq!(reopened.read(key).unwrap(), *blte_bytes);
    }
    assert!(reopened.verify(&mut |_, _| true).is_empty());
    assert!(matches!(
        reopened.read(&Key([9; 16])),
        Err(Error::NotStored(_))
    ));
}

#[test]
fn detects_and_repairs_corrupted_stored_object() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (key, blte_bytes) = sample_object(7, 400);
    store.write(&key, &blte_bytes).unwrap();
    store.flush().unwrap();

    let at = store.find(&key).unwrap();
    write_at(
        dir.path(),
        Extent {
            offset: at.offset + at.size - 1,
            ..at
        },
        &[!blte_bytes[blte_bytes.len() - 1]],
    )
    .unwrap();

    assert!(store.read(&key).is_err());
    let damaged = store.verify(&mut |_, _| true);
    assert_eq!(damaged, vec![short_key(&key)]);

    store.write(&key, &blte_bytes).unwrap();
    store.flush().unwrap();
    assert!(store.verify(&mut |_, _| true).is_empty());
    assert_eq!(store.read(&key).unwrap(), blte_bytes);
}

#[test]
fn supports_multipart_begin_resume_and_retain() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (key, blte_bytes) = sample_object(99, 512);
    let split = blte_bytes.len() / 2;

    let (begun, resumed) = store.begin(&key, blte_bytes.len() as u64, None).unwrap();
    assert!(!resumed);
    begun.write(0, &blte_bytes[..split]).unwrap();
    let spot = begun.spot();
    drop(begun);
    drop(store);

    let store = Store::open(dir.path()).unwrap();
    let (begun, resumed) = store
        .begin(&key, blte_bytes.len() as u64, Some(spot))
        .unwrap();
    assert!(resumed);
    assert_eq!(begun.read(0, split).unwrap(), &blte_bytes[..split]);
    begun.write(split as u64, &blte_bytes[split..]).unwrap();
    store.finish(&begun).unwrap();
    store.flush().unwrap();
    assert_eq!(store.read(&key).unwrap(), blte_bytes);

    let freed = store.retain(&|_| false);
    assert!(freed > 0);
    assert!(!store.contains(&key));
}

#[test]
fn rejects_second_concurrent_owner_and_damaged_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert!(matches!(
        Store::open(dir.path()),
        Err(Error::StorageBusy(_))
    ));
    let (key, blte_bytes) = sample_object(3, 64);
    store.write(&key, &blte_bytes).unwrap();
    store.flush().unwrap();
    drop(store);

    let idx_path = dir.path().join("0000000001.idx");
    let mut bytes = fs::read(&idx_path).unwrap();
    bytes[10] ^= 0xFF;
    fs::write(&idx_path, bytes).unwrap();
    assert!(matches!(
        Store::open(dir.path()),
        Err(Error::DamagedIndex { .. })
    ));
}

#[test]
fn flush_leaves_no_temp_idx_and_cleans_up_on_replace_failure() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (key, blte_bytes) = sample_object(42, 128);
    store.write(&key, &blte_bytes).unwrap();
    store.flush().unwrap();

    // No `.idx.tmp` files may linger after a successful flush.
    let leftover_tmp: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".idx.tmp"))
        .collect();
    assert!(leftover_tmp.is_empty());

    // Simulate a replacement failure by pre-creating a directory at the next bucket index path.
    let (key2, blte_bytes2) = sample_object(43, 128);
    store.write(&key2, &blte_bytes2).unwrap();
    let bucket = super::format::bucket_of(&short_key(&key2));
    let blocking_path = dir.path().join(format!("{bucket:02x}00000002.idx"));
    fs::create_dir(&blocking_path).unwrap();

    assert!(store.flush().is_err());
    assert!(!blocking_path.with_extension("idx.tmp").exists());
}
