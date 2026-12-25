// SPDX-License-Identifier: GPL-3.0-or-later
//! Chunked Range streaming for large BLTE objects and plain files (> 16 MiB)
//! so multi-hundred-MiB and ~1 GiB objects never buffer whole payloads in RAM.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use irori_tact::Key;
use irori_tact::blte::{self, ChunkInfo};
use irori_tact::store::Store;
use md5::{Digest as _, Md5};

use crate::error::{Error, Result, TargetPlatform};
use crate::installer::PlannedFile;
use crate::installer::cdn::{CdnClient, ObjectPlace, check_cancel, temp_sibling};
use crate::installer::commit::mark_executable_if_needed;

/// Objects/files larger than this threshold stream in Range batches instead of
/// buffering whole BLTE payloads in memory.
pub(crate) const STREAM_THRESHOLD: u64 = 16 * 1024 * 1024;

/// Maximum bytes fetched per Range batch when streaming chunks.
pub(crate) const STREAM_BATCH_BYTES: u64 = 16 * 1024 * 1024;

/// Stream a large BLTE object into the local CASC `store` using `Store::begin`
/// / `Store::finish`. Returns `Ok(Some(bytes_downloaded))` if streamed, or
/// `Ok(None)` if the object is headerless / unchunkable and must fall back to a
/// full download.
pub(crate) async fn stream_casc_object(
    cdn: &CdnClient,
    store: &Arc<Store>,
    ekey: &Key,
    place: ObjectPlace,
    archives: &[Key],
    cancel: Option<&AtomicBool>,
) -> Result<Option<u64>> {
    let Some((header, chunks)) =
        fetch_header_and_chunks(cdn, ekey, place, archives, cancel).await?
    else {
        return Ok(None);
    };
    let (begun, _) = {
        let store = Arc::clone(store);
        let key = *ekey;
        let size = place.size;
        tokio::task::spawn_blocking(move || store.begin(&key, size, None))
            .await
            .map_err(|e| Error::format("CASC worker", format!("begin task failed: {e}")))??
    };
    let begun = Arc::new(begun);
    {
        let begun = Arc::clone(&begun);
        let hdr = header.clone();
        tokio::task::spawn_blocking(move || begun.write(0, &hdr))
            .await
            .map_err(|e| Error::format("CASC worker", format!("write task failed: {e}")))??;
    }

    let batches = group_chunk_batches(header.len() as u64, &chunks, STREAM_BATCH_BYTES);
    let mut downloaded = header.len() as u64;
    for batch in batches {
        check_cancel(cancel)?;
        let bytes = fetch_verified_batch(cdn, ekey, place, archives, &batch, cancel).await?;
        let batch_len = bytes.len() as u64;
        let start = batch.start_offset;
        let begun = Arc::clone(&begun);
        tokio::task::spawn_blocking(move || begun.write(start, &bytes))
            .await
            .map_err(|e| Error::format("CASC worker", format!("write task failed: {e}")))??;
        downloaded = downloaded.saturating_add(batch_len);
    }

    {
        let store = Arc::clone(store);
        let begun = Arc::clone(&begun);
        tokio::task::spawn_blocking(move || store.finish(&begun))
            .await
            .map_err(|e| Error::format("CASC worker", format!("finish task failed: {e}")))??;
    }
    Ok(Some(downloaded))
}

/// Stream a large plain file to `dest` via a sibling `.irori.part` file,
/// verifying every chunk MD5 and the final decoded file MD5 before rename.
/// Returns `Ok(true)` if streamed, or `Ok(false)` to fall back to in-memory fetch.
pub(crate) async fn stream_plain_file(
    cdn: &CdnClient,
    file: &PlannedFile,
    dest: &Path,
    place: ObjectPlace,
    archives: &[Key],
    platform: TargetPlatform,
    cancel: Option<&AtomicBool>,
) -> Result<bool> {
    let Some((header, chunks)) =
        fetch_header_and_chunks(cdn, &file.encoding_key, place, archives, cancel).await?
    else {
        return Ok(false);
    };
    let declared_decoded: u64 = chunks.iter().map(|c| u64::from(c.decoded_size)).sum();
    if declared_decoded != file.size {
        return Err(Error::format(
            "BLTE",
            format!(
                "declared decoded size {declared_decoded} does not match manifest size {}",
                file.size
            ),
        ));
    }

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let tmp = temp_sibling(dest);
    let plan = PlainStreamPlan {
        file,
        place,
        archives,
        header_len: header.len() as u64,
        chunks: &chunks,
    };
    let write_result = stream_plain_file_to_tmp(cdn, &plan, &tmp, cancel).await;
    if let Err(err) = write_result {
        if let Err(clean_err) = std::fs::remove_file(&tmp) {
            tracing::warn!("could not clean up {}: {clean_err}", tmp.display());
        }
        return Err(err);
    }
    if let Err(err) = replace_temp_file(&tmp, dest) {
        if let Err(clean_err) = std::fs::remove_file(&tmp) {
            tracing::warn!("could not clean up {}: {clean_err}", tmp.display());
        }
        return Err(err);
    }
    mark_executable_if_needed(dest, &file.relative_path, platform);
    Ok(true)
}

struct PlainStreamPlan<'a> {
    file: &'a PlannedFile,
    place: ObjectPlace,
    archives: &'a [Key],
    header_len: u64,
    chunks: &'a [ChunkInfo],
}

async fn stream_plain_file_to_tmp(
    cdn: &CdnClient,
    plan: &PlainStreamPlan<'_>,
    tmp: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<()> {
    let mut out = File::create(tmp).map_err(|e| Error::io(tmp, e))?;
    let mut hasher = Md5::new();
    let batches = group_chunk_batches(plan.header_len, plan.chunks, STREAM_BATCH_BYTES);
    for batch in batches {
        check_cancel(cancel)?;
        let bytes = fetch_verified_batch(
            cdn,
            &plan.file.encoding_key,
            plan.place,
            plan.archives,
            &batch,
            cancel,
        )
        .await?;
        let mut cursor = 0usize;
        for chunk in &batch.chunks {
            let end = cursor.saturating_add(chunk.encoded_size as usize);
            let slice = bytes
                .get(cursor..end)
                .ok_or_else(|| Error::format("BLTE", "truncated streamed chunk batch"))?;
            cursor = end;
            let decoded = blte::decode_one_with_keys(chunk, slice, cdn.key_ring())?;
            hasher.update(&decoded);
            out.write_all(&decoded).map_err(|e| Error::io(tmp, e))?;
        }
    }
    out.sync_all().map_err(|e| Error::io(tmp, e))?;
    drop(out);

    let digest = hasher.finalize();
    let mut actual_bytes = [0u8; 16];
    actual_bytes.copy_from_slice(&digest);
    let actual = Key(actual_bytes);
    if actual != plan.file.content_key {
        return Err(Error::Integrity {
            what: plan.file.relative_path.to_string_lossy().into_owned(),
            expected: plan.file.content_key.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(())
}

fn replace_temp_file(tmp: &Path, dest: &Path) -> Result<()> {
    if let Err(err) = std::fs::rename(tmp, dest) {
        if dest.exists() {
            if let Err(rm_err) = std::fs::remove_file(dest) {
                tracing::warn!("could not replace existing {}: {rm_err}", dest.display());
            }
            std::fs::rename(tmp, dest).map_err(|e| Error::io(dest, e))?;
        } else {
            return Err(Error::io(dest, err));
        }
    }
    Ok(())
}

struct ChunkBatch {
    start_offset: u64,
    total_bytes: u64,
    chunks: Vec<ChunkInfo>,
}

fn group_chunk_batches(header_len: u64, chunks: &[ChunkInfo], max_batch: u64) -> Vec<ChunkBatch> {
    let mut batches: Vec<ChunkBatch> = Vec::new();
    let mut offset = header_len;
    for &chunk in chunks {
        let len = u64::from(chunk.encoded_size);
        let fits = batches
            .last()
            .is_some_and(|b| b.total_bytes.saturating_add(len) <= max_batch);
        if fits && let Some(last) = batches.last_mut() {
            last.total_bytes = last.total_bytes.saturating_add(len);
            last.chunks.push(chunk);
        } else {
            batches.push(ChunkBatch {
                start_offset: offset,
                total_bytes: len,
                chunks: vec![chunk],
            });
        }
        offset = offset.saturating_add(len);
    }
    batches
}

async fn fetch_header_and_chunks(
    cdn: &CdnClient,
    ekey: &Key,
    place: ObjectPlace,
    archives: &[Key],
    cancel: Option<&AtomicBool>,
) -> Result<Option<(Vec<u8>, Vec<ChunkInfo>)>> {
    if place.size < 8 {
        return Ok(None);
    }
    let target = range_target(ekey, place, archives)?;
    let prefix = cdn
        .fetch_verified_range(target, place.offset, 8, cancel, |_| Ok(()))
        .await?;
    let hdr_size = u64::from(blte::header_size(&prefix)?);
    if hdr_size == 0 || hdr_size > STREAM_BATCH_BYTES || hdr_size > place.size {
        return Ok(None);
    }
    let expected = *ekey;
    let header = cdn
        .fetch_verified_range(target, place.offset, hdr_size, cancel, |bytes| {
            Ok(expected.verify("BLTE header", bytes)?)
        })
        .await?;
    let chunks = blte::chunk_table(&header)?;
    let encoded_total: u64 = chunks.iter().map(|c| u64::from(c.encoded_size)).sum();
    if hdr_size.saturating_add(encoded_total) != place.size {
        return Err(Error::format(
            "BLTE",
            format!(
                "chunk table total {} does not match object size {}",
                hdr_size.saturating_add(encoded_total),
                place.size
            ),
        ));
    }
    Ok(Some((header, chunks)))
}

async fn fetch_verified_batch(
    cdn: &CdnClient,
    ekey: &Key,
    place: ObjectPlace,
    archives: &[Key],
    batch: &ChunkBatch,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    let target = range_target(ekey, place, archives)?;
    let abs_offset = place
        .offset
        .checked_add(batch.start_offset)
        .ok_or_else(|| Error::format("archive range", "range offset overflow"))?;
    cdn.fetch_verified_range(target, abs_offset, batch.total_bytes, cancel, |bytes| {
        let mut cursor = 0usize;
        for chunk in &batch.chunks {
            let end = cursor.saturating_add(chunk.encoded_size as usize);
            let slice = bytes
                .get(cursor..end)
                .ok_or_else(|| Error::format("BLTE", "short chunk batch"))?;
            chunk.checksum.verify("BLTE chunk", slice)?;
            cursor = end;
        }
        Ok(())
    })
    .await
}

fn range_target<'a>(ekey: &'a Key, place: ObjectPlace, archives: &'a [Key]) -> Result<&'a Key> {
    match place.archive {
        Some(idx) => archives
            .get(idx)
            .ok_or_else(|| Error::format("archive index", "archive ordinal out of range")),
        None => Ok(ekey),
    }
}
