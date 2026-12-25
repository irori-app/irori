// SPDX-License-Identifier: GPL-3.0-or-later
//! Async CDN object, config, manifest, and archive-range fetcher with MD5/BLTE
//! verification, HTTP 206 Range enforcement, retry with `Retry-After`, and
//! automatic per-mirror failover.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use irori_tact::Key;
use irori_tact::blte::{self, KeyRing};
use irori_tact::config::{BuildConfig, CdnConfig, KeyPair};
use irori_tact::download::DownloadManifest;
use irori_tact::encoding::EncodingTable;
use irori_tact::index::ArchiveIndex;
use irori_tact::install::InstallManifest;
use tokio::task::JoinSet;

use crate::error::{Error, Result};
use crate::http::{cdn_hash_url, is_safe_url_path, verify_md5};
use crate::installer::retry::{
    DEFAULT_MAX_ATTEMPTS, GetRequest, get_with_retry, wait_next_or_cancel,
};
use crate::ribbit::CdnRecord;

const CONFIG_LIMIT: u64 = 16 * 1024 * 1024;
const MANIFEST_LIMIT: u64 = 512 * 1024 * 1024;
const INDEX_LIMIT: u64 = 32 * 1024 * 1024;
/// Upper bound for a single buffered BLTE object (1 GiB, matching CASC `ARCHIVE_SIZE`).
const OBJECT_LIMIT: u64 = 1024 * 1024 * 1024;

/// Location of an encoded BLTE object on the CDN (inside an archive or loose).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObjectPlace {
    /// Index into `CdnConfig::archives()`, or `None` for a loose CDN data object.
    pub archive: Option<usize>,
    pub offset: u64,
    pub size: u64,
}

/// Async CDN fetcher bound to a product's [`CdnRecord`] and ordered server bases.
#[derive(Clone)]
pub(crate) struct CdnClient {
    client: reqwest::Client,
    bases: Vec<String>,
    cdn_path: String,
    keys: KeyRing,
}

impl CdnClient {
    pub fn new(
        client: reqwest::Client,
        record: &CdnRecord,
        cdn_base_override: Option<&str>,
    ) -> Result<Self> {
        if !is_safe_url_path(&record.path) {
            return Err(Error::UnsafePath(record.path.clone()));
        }
        let bases = match cdn_base_override {
            Some(base) => vec![base.trim_end_matches('/').to_owned()],
            None => record.server_bases(),
        };
        if bases.is_empty() {
            return Err(Error::format("cdns table", "no usable CDN server listed"));
        }
        Ok(Self {
            client,
            bases,
            cdn_path: record.path.trim_matches('/').to_owned(),
            keys: KeyRing::new(),
        })
    }

    pub fn add_key_ring_text(&mut self, text: &str) {
        let added = self.keys.add_text(text);
        tracing::debug!("loaded {added} key ring entries for BLTE decryption");
    }

    pub fn key_ring(&self) -> &KeyRing {
        &self.keys
    }

    /// Fetch and MD5-verify a config document (`BuildConfig`, `CdnConfig`, or `KeyRing`).
    pub async fn fetch_config(&self, key: &Key, cancel: Option<&AtomicBool>) -> Result<Vec<u8>> {
        let hex = key.to_hex();
        let prefix = format!("{}/config", self.cdn_path);
        self.fetch_verified_path(&prefix, &hex, &hex, CONFIG_LIMIT, cancel)
            .await
    }

    /// Fetch and parse a CDN archive index (`{cdn_path}/data/{key}.index`), reusing a cached copy if valid.
    pub async fn fetch_archive_index(
        &self,
        key: &Key,
        cache_dir: Option<&Path>,
        cancel: Option<&AtomicBool>,
    ) -> Result<ArchiveIndex> {
        let index_path = cache_dir.map(|dir| dir.join(format!("{}.index", key.to_hex())));
        if let Some(path) = &index_path
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(parsed) = ArchiveIndex::parse(bytes, key)
        {
            return Ok(parsed);
        }

        let hex = key.to_hex();
        let prefix = format!("{}/data", self.cdn_path);
        let suffix = format!("{hex}.index");
        let mut last_err = Error::format("archive index", "no CDN server available");
        for base in &self.bases {
            check_cancel(cancel)?;
            let url = cdn_hash_url_with_suffix(base, &prefix, &hex, &suffix)?;
            let req = GetRequest {
                url: &url,
                context: "CDN archive index",
                range: None,
                cookie: None,
                expected_status: None,
                limit: INDEX_LIMIT,
                max_attempts: DEFAULT_MAX_ATTEMPTS,
            };
            match get_with_retry(&self.client, &req, cancel).await {
                Ok(bytes) => match ArchiveIndex::parse(bytes, key) {
                    Ok(index) => {
                        if let Some(path) = &index_path
                            && let Err(err) = write_atomic(path, index.bytes())
                        {
                            tracing::warn!(
                                "failed to cache archive index {}: {err}",
                                path.display()
                            );
                        }
                        return Ok(index);
                    }
                    Err(err) => last_err = Error::Tact(err),
                },
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    /// Locate `wanted` encoding keys across all archives (and optional loose file index)
    /// concurrently, persisting `archive-group` into `cache_dir` when missing.
    pub async fn locate_objects<F>(
        &self,
        cdn_config: &CdnConfig,
        wanted: &HashSet<Key>,
        cache_dir: Option<&Path>,
        concurrency: usize,
        cancel: Option<&AtomicBool>,
        on_progress: F,
    ) -> Result<HashMap<Key, ObjectPlace>>
    where
        F: Fn(usize, usize),
    {
        let mut places = HashMap::with_capacity(wanted.len());
        let archive_group = cdn_config.archive_group()?;
        let group_path = match (cache_dir, archive_group) {
            (Some(dir), Some(key)) => Some(dir.join(format!("{}.index", key.to_hex()))),
            _ => None,
        };
        let need_group = group_path.as_ref().is_some_and(|path| !path.exists());
        if wanted.is_empty() && !need_group {
            return Ok(places);
        }

        let archives = cdn_config.archives()?;
        let archive_count = archives.len();
        let file_index = if wanted.is_empty() {
            None
        } else {
            cdn_config.file_index()?
        };
        let total = archive_count.saturating_add(usize::from(file_index.is_some()));
        let limit = concurrency.clamp(1, 32);
        let cache_owned: Option<PathBuf> = cache_dir.map(Path::to_path_buf);
        let task_cancel = Arc::new(AtomicBool::new(
            cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
        ));

        let mut active: JoinSet<Result<(Option<usize>, ArchiveIndex)>> = JoinSet::new();
        let mut done = 0usize;
        if total > 0 {
            on_progress(0, total);
        }
        let mut collected = need_group.then(|| vec![None; archive_count]);
        let mut sink = IndexSink {
            wanted,
            places: &mut places,
            collected: collected.as_mut(),
            done: &mut done,
            total,
            on_progress: &on_progress,
        };

        for (idx, archive_key) in archives.into_iter().enumerate() {
            if check_cancel(cancel).is_err() {
                task_cancel.store(true, Ordering::Relaxed);
                active.abort_all();
                return Err(Error::Cancelled);
            }
            while active.len() >= limit {
                drain_index_task(&mut active, &mut sink, cancel, &task_cancel).await?;
            }
            let cdn = self.clone();
            let dir = cache_owned.clone();
            let flag = Arc::clone(&task_cancel);
            active.spawn(async move {
                let index = cdn
                    .fetch_archive_index(&archive_key, dir.as_deref(), Some(flag.as_ref()))
                    .await?;
                Ok((Some(idx), index))
            });
        }
        if let Some(loose_key) = file_index {
            if check_cancel(cancel).is_err() {
                task_cancel.store(true, Ordering::Relaxed);
                active.abort_all();
                return Err(Error::Cancelled);
            }
            while active.len() >= limit {
                drain_index_task(&mut active, &mut sink, cancel, &task_cancel).await?;
            }
            let cdn = self.clone();
            let dir = cache_owned;
            let flag = Arc::clone(&task_cancel);
            active.spawn(async move {
                let index = cdn
                    .fetch_archive_index(&loose_key, dir.as_deref(), Some(flag.as_ref()))
                    .await?;
                Ok((None, index))
            });
        }
        while !active.is_empty() {
            drain_index_task(&mut active, &mut sink, cancel, &task_cancel).await?;
        }

        if let (Some(group_key), Some(path), Some(slots)) = (archive_group, group_path, collected)
            && !path.exists()
        {
            let ordered: Vec<ArchiveIndex> = slots.into_iter().flatten().collect();
            if ordered.len() == archive_count && !ordered.is_empty() {
                let grouped = ArchiveIndex::group(&ordered)?;
                if grouped.name() == group_key {
                    write_atomic(&path, grouped.bytes())?;
                }
            }
        }
        Ok(places)
    }

    /// Fetch and BLTE-verify an encoded object by its encoding key, failing over
    /// across CDN mirrors if any mirror returns corrupt bytes or HTTP errors.
    pub async fn fetch_blte_object(
        &self,
        ekey: &Key,
        place: Option<ObjectPlace>,
        archives: &[Key],
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>> {
        match place {
            Some(ObjectPlace {
                archive: Some(idx),
                offset,
                size,
            }) if size > 0 => {
                let archive_key = archives.get(idx).ok_or_else(|| {
                    Error::format("archive index", "archive ordinal out of range")
                })?;
                self.fetch_verified_range(archive_key, offset, size, cancel, |bytes| {
                    Ok(blte::verify(bytes, ekey)?)
                })
                .await
            }
            _ => {
                self.fetch_verified_loose(ekey, OBJECT_LIMIT, cancel, |bytes| {
                    Ok(blte::verify(bytes, ekey)?)
                })
                .await
            }
        }
    }

    /// Fetch a Range `[offset, offset + size)` from `{cdn_path}/data/{target}`
    /// requiring HTTP `206 Partial Content`, running `verify` inside the per-mirror
    /// failover loop so a corrupt mirror automatically fails over to the next.
    pub(crate) async fn fetch_verified_range<V>(
        &self,
        target: &Key,
        offset: u64,
        size: u64,
        cancel: Option<&AtomicBool>,
        verify: V,
    ) -> Result<Vec<u8>>
    where
        V: Fn(&[u8]) -> Result<()>,
    {
        if size == 0 {
            return Err(Error::format("archive range", "empty byte range"));
        }
        if size > OBJECT_LIMIT {
            return Err(Error::ResponseTooLarge {
                context: "CDN archive range",
                limit: OBJECT_LIMIT,
            });
        }
        let end = offset
            .checked_add(size)
            .and_then(|v| v.checked_sub(1))
            .ok_or_else(|| Error::format("archive range", "range arithmetic overflow"))?;
        let range_val = format!("bytes={offset}-{end}");
        let hex = target.to_hex();
        let prefix = format!("{}/data", self.cdn_path);
        let mut last_err = Error::format("CDN archive", "no CDN server available");
        for base in &self.bases {
            check_cancel(cancel)?;
            let url = cdn_hash_url(base, &prefix, &hex)?;
            let req = GetRequest {
                url: &url,
                context: "CDN archive range",
                range: Some(&range_val),
                cookie: None,
                expected_status: Some(206),
                limit: size,
                max_attempts: DEFAULT_MAX_ATTEMPTS,
            };
            match get_with_retry(&self.client, &req, cancel).await {
                Ok(bytes) if bytes.len() as u64 == size => match verify(&bytes) {
                    Ok(()) => return Ok(bytes),
                    Err(err) if is_server_specific(&err) => last_err = err,
                    Err(err) => return Err(err),
                },
                Ok(bytes) => {
                    last_err = Error::format(
                        "archive range",
                        format!("expected {size} bytes, got {}", bytes.len()),
                    );
                }
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) if is_server_specific(&err) => last_err = err,
                Err(err) => return Err(err),
            }
        }
        Err(last_err)
    }

    /// Fetch, verify, and decode the build's [`EncodingTable`].
    pub async fn fetch_encoding_table(
        &self,
        build: &BuildConfig,
        cancel: Option<&AtomicBool>,
    ) -> Result<EncodingTable> {
        let keys = build.encoding()?;
        let limit = build
            .encoding_size()
            .map(|s| s.content.min(MANIFEST_LIMIT))
            .unwrap_or(MANIFEST_LIMIT);
        let decoded = self
            .fetch_decoded_loose(
                "encoding table",
                &keys.encoding,
                &keys.content,
                limit,
                cancel,
            )
            .await?;
        Ok(EncodingTable::parse(&decoded)?)
    }

    /// Fetch, verify, and decode the build's [`InstallManifest`].
    pub async fn fetch_install_manifest(
        &self,
        build: &BuildConfig,
        encoding: &EncodingTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<InstallManifest> {
        let pair = build.install()?;
        let limit = build
            .install_size()
            .map(|s| s.content.min(MANIFEST_LIMIT))
            .unwrap_or(MANIFEST_LIMIT);
        let decoded = self
            .fetch_manifest_bytes("install manifest", pair, encoding, limit, cancel)
            .await?;
        Ok(InstallManifest::parse(&decoded)?)
    }

    /// Fetch, verify, and decode the build's [`DownloadManifest`], if declared in `build`.
    pub async fn fetch_download_manifest(
        &self,
        build: &BuildConfig,
        encoding: &EncodingTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<DownloadManifest>> {
        let pair = match build.download() {
            Ok(p) => p,
            Err(irori_tact::Error::MissingConfigKey(_)) => return Ok(None),
            Err(err) => return Err(Error::Tact(err)),
        };
        let limit = build
            .download_size()
            .map(|s| s.content.min(MANIFEST_LIMIT))
            .unwrap_or(MANIFEST_LIMIT);
        let decoded = self
            .fetch_manifest_bytes("download manifest", pair, encoding, limit, cancel)
            .await?;
        Ok(Some(DownloadManifest::parse(&decoded)?))
    }

    async fn fetch_manifest_bytes(
        &self,
        what: &'static str,
        pair: KeyPair,
        encoding: &EncodingTable,
        limit: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>> {
        let ekey = match pair.encoding {
            Some(ekey) => ekey,
            None => encoding
                .lookup(&pair.content)
                .and_then(|entry| entry.encoding_keys.first().copied())
                .ok_or_else(|| Error::format(what, "encoding key not found in encoding table"))?,
        };
        self.fetch_decoded_loose(what, &ekey, &pair.content, limit, cancel)
            .await
    }

    async fn fetch_decoded_loose(
        &self,
        what: &'static str,
        ekey: &Key,
        content_key: &Key,
        limit: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>> {
        let hex = ekey.to_hex();
        let prefix = format!("{}/data", self.cdn_path);
        let mut last_err = Error::format(what, "no CDN server available");
        for base in &self.bases {
            check_cancel(cancel)?;
            let url = cdn_hash_url(base, &prefix, &hex)?;
            let req = GetRequest {
                url: &url,
                context: what,
                range: None,
                cookie: None,
                expected_status: None,
                limit: OBJECT_LIMIT,
                max_attempts: DEFAULT_MAX_ATTEMPTS,
            };
            let decoded_res = match get_with_retry(&self.client, &req, cancel).await {
                Ok(raw) => (|| -> Result<Vec<u8>> {
                    blte::verify(&raw, ekey)?;
                    let decoded = blte::decode_with_keys(&raw, limit, &self.keys)?;
                    content_key.verify(what, &decoded)?;
                    Ok(decoded)
                })(),
                Err(err) => Err(err),
            };
            match decoded_res {
                Ok(decoded) => return Ok(decoded),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) if is_server_specific(&err) => last_err = err,
                Err(err) => return Err(err),
            }
        }
        Err(last_err)
    }

    async fn fetch_verified_loose<V>(
        &self,
        ekey: &Key,
        limit: u64,
        cancel: Option<&AtomicBool>,
        verify: V,
    ) -> Result<Vec<u8>>
    where
        V: Fn(&[u8]) -> Result<()>,
    {
        let hex = ekey.to_hex();
        let prefix = format!("{}/data", self.cdn_path);
        let mut last_err = Error::format("CDN object", "no CDN server available");
        for base in &self.bases {
            check_cancel(cancel)?;
            let url = cdn_hash_url(base, &prefix, &hex)?;
            let req = GetRequest {
                url: &url,
                context: "CDN object",
                range: None,
                cookie: None,
                expected_status: None,
                limit,
                max_attempts: DEFAULT_MAX_ATTEMPTS,
            };
            match get_with_retry(&self.client, &req, cancel).await {
                Ok(bytes) => match verify(&bytes) {
                    Ok(()) => return Ok(bytes),
                    Err(err) if is_server_specific(&err) => last_err = err,
                    Err(err) => return Err(err),
                },
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) if is_server_specific(&err) => last_err = err,
                Err(err) => return Err(err),
            }
        }
        Err(last_err)
    }

    async fn fetch_verified_path(
        &self,
        prefix: &str,
        hash: &str,
        expected_md5: &str,
        limit: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>> {
        let mut last_err = Error::format("CDN config", "no CDN server available");
        for base in &self.bases {
            check_cancel(cancel)?;
            let url = cdn_hash_url(base, prefix, hash)?;
            let req = GetRequest {
                url: &url,
                context: "CDN config",
                range: None,
                cookie: None,
                expected_status: None,
                limit,
                max_attempts: DEFAULT_MAX_ATTEMPTS,
            };
            match get_with_retry(&self.client, &req, cancel)
                .await
                .and_then(|bytes| verify_md5("CDN config", expected_md5, bytes))
            {
                Ok(bytes) => return Ok(bytes),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }
}

/// Errors that another CDN mirror might not reproduce (transport failures,
/// wrong sizes, corrupted payloads). Object-intrinsic errors such as missing
/// decryption keys or declared-size violations fail fast.
fn is_server_specific(err: &Error) -> bool {
    matches!(
        err,
        Error::Http { .. }
            | Error::Integrity { .. }
            | Error::Format { .. }
            | Error::Tact(irori_tact::Error::Integrity { .. } | irori_tact::Error::Format { .. })
    )
}

fn cdn_hash_url_with_suffix(base: &str, prefix: &str, hash: &str, suffix: &str) -> Result<String> {
    let (Some(p1), Some(p2)) = (hash.get(..2), hash.get(2..4)) else {
        return Err(Error::format("CDN hash", "hash shorter than 4 chars"));
    };
    Ok(format!(
        "{}/{}/{p1}/{p2}/{suffix}",
        base.trim_end_matches('/'),
        prefix.trim_matches('/')
    ))
}

struct IndexSink<'a, F> {
    wanted: &'a HashSet<Key>,
    places: &'a mut HashMap<Key, ObjectPlace>,
    collected: Option<&'a mut Vec<Option<ArchiveIndex>>>,
    done: &'a mut usize,
    total: usize,
    on_progress: &'a F,
}

async fn drain_index_task<F>(
    active: &mut JoinSet<Result<(Option<usize>, ArchiveIndex)>>,
    sink: &mut IndexSink<'_, F>,
    cancel: Option<&AtomicBool>,
    task_cancel: &AtomicBool,
) -> Result<()>
where
    F: Fn(usize, usize),
{
    let Some(joined) = wait_next_or_cancel(active, cancel, task_cancel).await? else {
        return Ok(());
    };
    match joined {
        Ok(Ok((archive_idx, index))) => {
            for entry in index.entries() {
                if !sink.wanted.contains(&entry.key) {
                    continue;
                }
                match archive_idx {
                    Some(idx) => {
                        sink.places.insert(
                            entry.key,
                            ObjectPlace {
                                archive: Some(idx),
                                offset: entry.offset,
                                size: u64::from(entry.size),
                            },
                        );
                    }
                    None => {
                        sink.places.entry(entry.key).or_insert(ObjectPlace {
                            archive: None,
                            offset: 0,
                            size: u64::from(entry.size),
                        });
                    }
                }
            }
            if let (Some(idx), Some(slots)) = (archive_idx, sink.collected.as_deref_mut())
                && let Some(slot) = slots.get_mut(idx)
            {
                *slot = Some(index);
            }
            *sink.done += 1;
            (sink.on_progress)(*sink.done, sink.total);
            Ok(())
        }
        Ok(Err(err)) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(err)
        }
        Err(join_err) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(Error::format(
                "archive index worker",
                format!("index task failed: {join_err}"),
            ))
        }
    }
}

pub(crate) fn check_cancel(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Atomically write `bytes` to `path` via a sibling `.irori.part` file + rename,
/// cleaning up the partial file if any write, sync, or rename step fails.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let tmp = temp_sibling(path);
    let write_res = (|| -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(err) = write_res {
        if let Err(clean_err) = std::fs::remove_file(&tmp) {
            tracing::warn!("could not clean up {}: {clean_err}", tmp.display());
        }
        return Err(Error::io(&tmp, err));
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        if path.exists() {
            if let Err(rm_err) = std::fs::remove_file(path) {
                tracing::warn!("could not replace existing {}: {rm_err}", path.display());
            }
            if let Err(retry_err) = std::fs::rename(&tmp, path) {
                if let Err(clean_err) = std::fs::remove_file(&tmp) {
                    tracing::warn!("could not clean up {}: {clean_err}", tmp.display());
                }
                return Err(Error::io(path, retry_err));
            }
        } else {
            if let Err(clean_err) = std::fs::remove_file(&tmp) {
                tracing::warn!("could not clean up {}: {clean_err}", tmp.display());
            }
            return Err(Error::io(path, err));
        }
    }
    Ok(())
}

pub(crate) fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".irori.part");
    path.with_file_name(name)
}
