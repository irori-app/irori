//! Whole-file streaming downloads with HTTP range resume, multi-range
//! segmented dispatch (`stream_segmented`), and connection recycling.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use futures::StreamExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use super::segmented::SegmentedOutcome;
use super::support::{file_len, inflate_file, redact, stalled};
use super::{Ctx, Error, STALL};
use crate::adapt::Watchdog;
use crate::path;
use crate::plan::{Codec, FileEntry};

impl Ctx {
    /// Download a whole-file object into `<dest>.irori-part`, resuming what
    /// an earlier attempt left, then verify and move it into place. Servers
    /// are tried in `order`, starting at the `attempt`th.
    pub(super) async fn stream_file(
        &self,
        f: &FileEntry,
        dest: &Path,
        order: &[usize],
        attempt: u32,
    ) -> Result<(), Error> {
        let part = path::part_path(dest);
        let seg = path::seg_path(dest);
        let chunk = &f.parts[0].chunk;
        if chunk.urls.is_empty() && self.signing.is_none() {
            return Err(Error::Other(anyhow::anyhow!("no download address")));
        }
        let mut counted = 0u64;
        let result = async {
            let can_segment = matches!(chunk.codec, Codec::Raw)
                && chunk.range.is_none()
                && f.size >= self.segment_min_size
                && self.max_workers >= 2
                && (!part.exists() || seg.exists());
            let mut used_segmented = false;
            if can_segment {
                let allow_resume = attempt == 0;
                if let Some(s) = &self.signing {
                    let url = s.url(&chunk.key, &self.cancel).await?;
                    match self
                        .stream_segmented(f, &part, &seg, url, allow_resume, &mut counted)
                        .await
                    {
                        Ok(SegmentedOutcome::Done) => used_segmented = true,
                        Ok(SegmentedOutcome::Fallback) => {}
                        Err(e) => {
                            if matches!(e, Error::Corrupt(_)) {
                                let _ = tokio::fs::remove_file(&part).await;
                                let _ = tokio::fs::remove_file(&seg).await;
                            }
                            return Err(e);
                        }
                    }
                } else {
                    let n = order.len();
                    let mut tried = 0;
                    loop {
                        let url = chunk.urls[order[(attempt as usize + tried) % n]].clone();
                        match self
                            .stream_segmented(f, &part, &seg, url, allow_resume, &mut counted)
                            .await
                        {
                            Ok(SegmentedOutcome::Done) => {
                                used_segmented = true;
                                break;
                            }
                            Ok(SegmentedOutcome::Fallback) => break,
                            Err(Error::Status { .. }) if tried + 1 < n => {
                                self.stats.sub_done(counted);
                                counted = 0;
                                tried += 1;
                            }
                            Err(e) => {
                                if matches!(e, Error::Corrupt(_)) {
                                    let _ = tokio::fs::remove_file(&part).await;
                                    let _ = tokio::fs::remove_file(&seg).await;
                                }
                                return Err(e);
                            }
                        }
                    }
                }
            }
            if !used_segmented {
                if let Some(s) = &self.signing {
                    let url = s.url(&chunk.key, &self.cancel).await?;
                    let res = self
                        .stream_once(&url, &part, chunk.download_size, chunk.range, &mut counted)
                        .await;
                    if let Err(Error::Status { status, .. }) = &res
                        && matches!(status.as_u16(), 401 | 403 | 404 | 410)
                    {
                        // Likely an expired signature or link: sign again on the
                        // next attempt, and name the answer in case it wasn't.
                        s.forget(&chunk.key);
                        return Err(Error::Corrupt(format!(
                            "the server answered {status}; the download address may have expired"
                        )));
                    }
                    res?;
                } else {
                    // Other mirrors are tried right away when one refuses the request.
                    let n = order.len();
                    let mut tried = 0;
                    loop {
                        let url = &chunk.urls[order[(attempt as usize + tried) % n]];
                        match self
                            .stream_once(url, &part, chunk.download_size, chunk.range, &mut counted)
                            .await
                        {
                            Err(Error::Status { .. }) if tried + 1 < n => {
                                self.stats.sub_done(counted);
                                counted = 0;
                                tried += 1;
                            }
                            other => break other,
                        }
                    }?;
                }
            }
            let finished = if matches!(chunk.codec, Codec::Deflate) {
                let inflated = part.with_extension("irori-inflate");
                let (src, dst, max_size) = (part.clone(), inflated.clone(), f.size);
                irori_core::task::spawn_blocking(move || inflate_file(&src, &dst, max_size))
                    .await
                    .map_err(|e| Error::Other(e.into()))?
                    .map_err(|e| Error::Corrupt(format!("{}: {e}", f.path)))?;
                let _ = tokio::fs::remove_file(&part).await;
                // Progress counted compressed bytes; account for the file.
                self.stats.sub_done(counted);
                self.stats.add_done(f.size);
                counted = f.size;
                inflated
            } else {
                part.clone()
            };
            if !self.intact(&finished, f).await? {
                let _ = tokio::fs::remove_file(&finished).await;
                let _ = tokio::fs::remove_file(&seg).await;
                return Err(Error::Corrupt(format!(
                    "{} does not match its checksum",
                    f.path
                )));
            }
            irori_core_io::fs_part::finalize_part_async(&finished, dest).await?;
            let _ = tokio::fs::remove_file(&seg).await;
            Ok(())
        }
        .await;
        if result.is_err() {
            // The next attempt counts whatever of the part file survives.
            self.stats.sub_done(counted);
        }
        result
    }

    /// Multi-range parallel streaming for large (`>= 32 MiB`) raw whole-file
    /// objects without a manifest sub-range.
    ///
    /// Resolves the URL once (re-signing on 401/403/404/410), probes
    /// `Range: bytes=0-0` + `Accept-Encoding: identity`, enables sparse storage
    /// (falling back to single-stream on FAT32/exFAT), opens `2..=8` parallel
    /// range streams bounded by `self.requests` (`Gate`), and writes buffered
    /// ~256 KiB blocks via 100%-safe positional writes to one shared `File`.
    async fn stream_segmented(
        &self,
        f: &FileEntry,
        part: &Path,
        seg_path: &Path,
        initial_url: String,
        allow_resume: bool,
        counted: &mut u64,
    ) -> Result<SegmentedOutcome, Error> {
        let chunk = &f.parts[0].chunk;
        let shared_url = Arc::new(tokio::sync::RwLock::new(initial_url));
        let resign_lock = Arc::new(tokio::sync::Mutex::new(()));
        let resigns = Arc::new(AtomicU32::new(0));

        let validator = match self
            .probe_segmented(&chunk.key, f.size, &shared_url, &resign_lock, &resigns)
            .await?
        {
            Some(v) => v,
            None => return Ok(SegmentedOutcome::Fallback),
        };

        let (file, state) = match self
            .open_segmented_files(part, seg_path, f.size, validator, allow_resume)
            .await?
        {
            Some(pair) => pair,
            None => return Ok(SegmentedOutcome::Fallback),
        };

        let already = state.downloaded_bytes();
        self.stats.add_done(already);
        let seg_counted = Arc::new(AtomicU64::new(already));
        let n_segments = state.segments.len();
        let state = Arc::new(std::sync::Mutex::new(state));
        let persist_lock = Arc::new(tokio::sync::Mutex::new(()));
        let seg_cancel = self.cancel.child_token();

        let workers = (0..n_segments).map(|idx| {
            self.stream_segment_worker(
                idx,
                &chunk.key,
                f.size,
                file.clone(),
                seg_path,
                &state,
                &persist_lock,
                &shared_url,
                &resign_lock,
                &resigns,
                &seg_counted,
                &seg_cancel,
            )
        });
        let results = futures::future::join_all(workers).await;
        *counted = seg_counted.load(Ordering::Relaxed);

        let mut first_err: Option<Error> = None;
        for res in results {
            if let Err(e) = res {
                match (&first_err, &e) {
                    (None, _) => first_err = Some(e),
                    (Some(Error::Cancelled), err) if !matches!(err, Error::Cancelled) => {
                        first_err = Some(e);
                    }
                    _ => {}
                }
            }
        }
        if let Some(err) = first_err {
            return Err(if self.cancel.is_cancelled() {
                Error::Cancelled
            } else {
                err
            });
        }

        irori_core::task::spawn_blocking(move || file.sync_data())
            .await
            .map_err(|e| Error::Other(e.into()))??;
        Ok(SegmentedOutcome::Done)
    }

    /// Re-probe the server's total with `Range: bytes=0-0`, after an
    /// overshoot showed the plan's size is stale. `None` when the server
    /// names no usable total: the original error stands. Never throws away
    /// cancellation.
    async fn probe_total(&self, url: &str) -> Result<Option<u64>, Error> {
        if self.cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let req = self
            .client
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        let resp = match self.send(req, url).await {
            Ok(r) => r,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) => return Ok(None),
        };
        match resp.status() {
            reqwest::StatusCode::PARTIAL_CONTENT => Ok(resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(super::segmented::parse_content_range)
                .map(|(_, _, total)| total)),
            s if s.is_success() => Ok(resp.content_length()),
            _ => Ok(None),
        }
    }

    async fn stream_once(
        &self,
        url: &str,
        part: &Path,
        size: u64,
        range: Option<(u64, u64)>,
        counted: &mut u64,
    ) -> Result<(), Error> {
        let unknown_size = self.allow_unknown_size && size == 0 && range.is_none();
        let mut have = file_len(part).await.unwrap_or(0);
        if !unknown_size && have > size {
            tokio::fs::remove_file(part).await?;
            have = 0;
        }
        // What an earlier attempt left on disk counts as done.
        self.stats.add_done(have);
        *counted = have;
        if !unknown_size && have == size {
            return Ok(());
        }

        let _permit = self
            .requests
            .acquire(&self.cancel)
            .await
            .ok_or(Error::Cancelled)?;
        // The plan's size can go stale (a rebuilt archive, a resized file):
        // on an overshoot, re-probe once and adopt the server's total
        // instead of failing every attempt on the old budget.
        let mut size = size;
        let mut adopted = false;
        loop {
            let started = Instant::now();
            let before = *counted;
            let result = self
                .stream_body(url, part, size, range, unknown_size, have, counted)
                .await;
            self.score(
                url,
                &result,
                counted.saturating_sub(before),
                started.elapsed(),
            );
            match result {
                Err(Error::OverBudget { .. })
                    if !self.strict_budget && range.is_none() && !unknown_size && !adopted =>
                {
                    adopted = true;
                    let total = self.probe_total(url).await?;
                    if let Some(total) = total.filter(|t| *t > size) {
                        tracing::debug!(
                            "adopting re-probed size {total} (planned {size}) for {}",
                            redact(url)
                        );
                        self.stats.sub_done(*counted);
                        *counted = 0;
                        have = 0;
                        size = total;
                        continue;
                    }
                }
                _ => {}
            }
            return result;
        }
    }

    /// The request of [`Self::stream_once`], appending to the `have` bytes
    /// of `part`.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    async fn stream_body(
        &self,
        url: &str,
        part: &Path,
        size: u64,
        range: Option<(u64, u64)>,
        unknown_size: bool,
        mut have: u64,
        counted: &mut u64,
    ) -> Result<(), Error> {
        let mut req = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        match range {
            Some((start, len)) => {
                req = req.header(
                    reqwest::header::RANGE,
                    format!("bytes={}-{}", start + have, start + len - 1),
                )
            }
            None if have > 0 => req = req.header(reqwest::header::RANGE, format!("bytes={have}-")),
            None => {}
        }
        let resp = self.send(req, url).await?;
        let status = resp.status();
        let append = match status {
            reqwest::StatusCode::PARTIAL_CONTENT => have > 0,
            s if s.is_success() && range.is_some() => {
                return Err(Error::Other(anyhow::anyhow!(
                    "the server does not support partial downloads"
                )));
            }
            s if s.is_success() => false,
            status => {
                return Err(Error::Status {
                    status,
                    url: redact(url),
                });
            }
        };
        let file = if append {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(part)
                .await?
        } else {
            self.stats.sub_done(*counted);
            *counted = 0;
            have = 0;
            tokio::fs::File::create(part).await?
        };
        let mut out = tokio::io::BufWriter::with_capacity(1 << 20, file);
        let mut body = resp.bytes_stream();
        let mut watch = Watchdog::new(STALL, Instant::now());
        let generation = self.generation();
        loop {
            let waited = Instant::now();
            let next = tokio::select! {
                _ = self.cancel.cancelled() => {
                    out.flush().await?;
                    return Err(Error::Cancelled);
                }
                n = tokio::time::timeout(STALL, body.next()) => n,
            };
            self.stats.add_net_wait(waited.elapsed());
            let bytes = match next {
                Ok(None) => break,
                Ok(Some(Ok(b))) => b,
                Ok(Some(Err(e))) => {
                    // Keep what arrived for the next attempt.
                    out.flush().await?;
                    return Err(e.into());
                }
                Err(_) => {
                    out.flush().await?;
                    return Err(stalled(url));
                }
            };
            let n = bytes.len() as u64;
            if !unknown_size && have + n > size {
                drop(out);
                tokio::fs::remove_file(part).await?;
                return Err(Error::OverBudget {
                    planned: size,
                    received: have + n,
                });
            }
            watch.pause(self.throttle(bytes.len()).await?);
            let writing = Instant::now();
            out.write_all(&bytes).await?;
            self.stats.add_disk_wait(writing.elapsed());
            have += n;
            *counted += n;
            self.stats.add_received(n);
            self.stats.add_written(n);
            self.stats.add_done(n);
            if let Err(e) = watch.feed(n, Instant::now()) {
                out.flush().await?;
                return Err(Error::Interrupted(format!("{}: {e}", redact(url))));
            }
            if !unknown_size && have < size && self.generation() != generation {
                // Keep what arrived; the rest comes on a new connection.
                out.flush().await?;
                return Err(Error::Recycled);
            }
        }
        out.flush().await?;
        if !unknown_size && have != size {
            return Err(Error::Interrupted(format!(
                "the connection closed after {have} of {size} bytes"
            )));
        }
        Ok(())
    }

    /// Send `req`, giving up on a server that does not answer in time.
    pub(super) async fn send(
        &self,
        req: reqwest::RequestBuilder,
        url: &str,
    ) -> Result<reqwest::Response, Error> {
        self.send_cancellable(req, url, &self.cancel).await
    }

    pub(super) async fn send_cancellable(
        &self,
        mut req: reqwest::RequestBuilder,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, Error> {
        let close = self
            .recycle
            .to_close
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok();
        if close {
            req = req.header(reqwest::header::CONNECTION, "close");
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(Error::Cancelled),
            r = tokio::time::timeout(STALL * 2, req.send()) => match r {
                Ok(r) => Ok(r?),
                Err(_) => Err(stalled(url)),
            },
        }
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod recycle_tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    use tokio_util::sync::CancellationToken;

    use super::super::segmented::{SEGMENT_MIN_SIZE, SEGMENT_TARGET_SIZE};
    use super::super::support::ChunkCache;
    use super::super::{Ctx, Recycle};
    use crate::adapt::{Gate, Hosts};
    use crate::plan::FileEntry;
    use crate::progress::Stats;
    use crate::test_server::{TestServer, serve_bytes};

    /// Heroic #6018: after a slump, a stream stops and resumes where it was
    /// on a new connection, without counting as a failure, and the next
    /// requests close their connections.
    #[tokio::test]
    async fn streams_continue_on_new_connections() {
        let body: Vec<u8> = (0..512 * 1024u32).map(|i| (i % 251) as u8).collect();
        let served = body.clone();
        let server = TestServer::start(move |req| {
            let mut resp = serve_bytes(req, &served, true);
            resp.chunk_delay = Some(Duration::from_millis(15));
            resp
        });
        let dir = tempfile::tempdir().unwrap();
        let digest = {
            use sha2::Digest as _;
            crate::Digest::new(
                crate::Algorithm::Sha256,
                sha2::Sha256::digest(&body).to_vec(),
            )
        };
        let file = FileEntry::whole(
            "big.bin".into(),
            body.len() as u64,
            Some(digest),
            vec![server.url("/big.bin")],
        );
        let files = [file.clone()];
        let ctx = Arc::new(Ctx {
            client: reqwest::Client::new(),
            root: dir.path().to_path_buf(),
            requests: Gate::new(4),
            assemble_slots: tokio::sync::Semaphore::new(4),
            max_workers: 4,
            hosts: Hosts::default(),
            limiter: None,
            cache: ChunkCache::new(&files, 1 << 20),
            stats: Arc::new(Stats::new(body.len() as u64)),
            cancel: CancellationToken::new(),
            journal: None,
            retries: 1,
            signing: None,
            prefetch: 4,
            recycle: Recycle::default(),
            allow_unknown_size: false,
            strict_budget: false,
            segment_min_size: SEGMENT_MIN_SIZE,
            segment_target_size: SEGMENT_TARGET_SIZE,
            sparse_fn: irori_core_io::fs_part::set_sparse_if_supported,
        });
        let task = {
            let ctx = ctx.clone();
            tokio::spawn(async move { ctx.process_file(&file).await })
        };
        while ctx.stats.received.load(Relaxed) < 64 * 1024 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        ctx.replace_connections(4);
        task.await.unwrap().unwrap();

        assert_eq!(std::fs::read(dir.path().join("big.bin")).unwrap(), body);
        assert_eq!(ctx.stats.failures.load(Relaxed), 0);
        let requests = server.requests();
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert!(requests[0].header("range").is_none());
        let range = requests[1].header("range").unwrap();
        let from: usize = range
            .strip_prefix("bytes=")
            .and_then(|s| s.strip_suffix('-'))
            .unwrap_or("")
            .parse()
            .unwrap();
        assert!(from >= 64 * 1024 && from < body.len(), "{range}");
        assert_eq!(ctx.recycle.to_close.load(Relaxed), 3);
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod oversize_tests {
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    use super::super::segmented::{SEGMENT_MIN_SIZE, SEGMENT_TARGET_SIZE};
    use super::super::support::ChunkCache;
    use super::super::{Ctx, Recycle};
    use crate::adapt::{Gate, Hosts};
    use crate::plan::FileEntry;
    use crate::progress::Stats;
    use crate::test_server::{Resp, TestServer};

    fn ctx_for(
        dir: &std::path::Path,
        file: &FileEntry,
        workers: usize,
        segment_min_size: u64,
    ) -> Arc<Ctx> {
        let files = [file.clone()];
        Arc::new(Ctx {
            client: reqwest::Client::new(),
            root: dir.to_path_buf(),
            requests: Gate::new(4),
            assemble_slots: tokio::sync::Semaphore::new(4),
            max_workers: workers,
            hosts: Hosts::default(),
            limiter: None,
            cache: ChunkCache::new(&files, 1 << 20),
            stats: Arc::new(Stats::new(files[0].size)),
            cancel: CancellationToken::new(),
            journal: None,
            retries: 0,
            signing: None,
            prefetch: 4,
            recycle: Recycle::default(),
            allow_unknown_size: false,
            strict_budget: false,
            segment_min_size,
            segment_target_size: SEGMENT_TARGET_SIZE,
            sparse_fn: irori_core_io::fs_part::set_sparse_if_supported,
        })
    }

    fn whole_file(url: String, size: u64) -> FileEntry {
        FileEntry::whole("over.bin".into(), size, None, vec![url])
    }

    /// A stale plan size is re-probed once and adopted: the download
    /// completes instead of failing every attempt.
    #[tokio::test]
    async fn overshoot_adopts_reprobed_total() {
        let body: Vec<u8> = (0..256 * 1024u32).map(|i| (i % 251) as u8).collect();
        let served = body.clone();
        let server = TestServer::start(move |req| {
            if req.header("range") == Some("bytes=0-0") {
                // The probe learns the real total: 256 KiB.
                return Resp {
                    status: 206,
                    headers: vec![(
                        "Content-Range".into(),
                        format!("bytes 0-0/{}", served.len()),
                    )],
                    body: served[..1].to_vec(),
                    ..Default::default()
                };
            }
            // Anything else gets the whole body.
            Resp {
                status: 200,
                headers: vec![("Content-Length".into(), served.len().to_string())],
                body: served.clone(),
                ..Default::default()
            }
        });
        let dir = tempfile::tempdir().unwrap();
        // max_workers: 1 keeps this on the single-stream path.
        // Stale plan: the API named 100 bytes, the server holds 256 KiB.
        let file = whole_file(server.url("/over.bin"), 100);
        let ctx = ctx_for(dir.path(), &file, 1, SEGMENT_MIN_SIZE);
        ctx.process_file(&file).await.unwrap();
        assert_eq!(std::fs::read(dir.path().join("over.bin")).unwrap(), body);
        let probes = server
            .requests()
            .iter()
            .filter(|r| r.header("range") == Some("bytes=0-0"))
            .count();
        assert_eq!(probes, 1, "one re-probe, not a loop");
    }

    /// When the re-probe agrees with the plan, the original overshoot
    /// error stands: no silent growth, no retry loop.
    #[tokio::test]
    async fn agreeing_probe_keeps_original_error() {
        let body: Vec<u8> = (0..256 * 1024u32).map(|i| (i % 251) as u8).collect();
        let served = body.clone();
        let server = TestServer::start(move |req| {
            if req.header("range") == Some("bytes=0-0") {
                return Resp {
                    status: 206,
                    headers: vec![("Content-Range".into(), "bytes 0-0/100".into())],
                    body: served[..1].to_vec(),
                    ..Default::default()
                };
            }
            Resp {
                status: 200,
                headers: vec![("Content-Length".into(), served.len().to_string())],
                body: served.clone(),
                ..Default::default()
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let file = whole_file(server.url("/over.bin"), 100);
        let ctx = ctx_for(dir.path(), &file, 1, SEGMENT_MIN_SIZE);
        let err = ctx.process_file(&file).await.unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("of 100 bytes planned"),
            "original overshoot stands: {msg}"
        );
    }

    /// Segmented downloads name the plan segment and the received bytes
    /// when a segment overruns.
    #[tokio::test]
    async fn segmented_overshoot_names_numbers() {
        let body: Vec<u8> = (0..256 * 1024u32).map(|i| (i % 251) as u8).collect();
        let served = body.clone();
        let total = body.len();
        let server = TestServer::start(move |req| {
            let range = req.header("range").unwrap_or("");
            let (start, end) = range
                .strip_prefix("bytes=")
                .and_then(|r| r.split_once('-'))
                .map(|(a, b)| (a.parse().unwrap_or(0usize), b.parse().unwrap_or(0usize)))
                .unwrap_or((0, 0));
            // Agree on the plan total, then send past the asked range.
            let overlong = served[start..total.min(end + 65536 + 1)].to_vec();
            Resp {
                status: 206,
                headers: vec![(
                    "Content-Range".into(),
                    format!("bytes {start}-{end}/{total}"),
                )],
                body: overlong,
                ..Default::default()
            }
        });
        let dir = tempfile::tempdir().unwrap();
        // Small segments force the multi-range path on a small body.
        let file = whole_file(server.url("/over.bin"), body.len() as u64);
        let ctx = ctx_for(dir.path(), &file, 4, 64 * 1024);
        let err = ctx.process_file(&file).await.unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("got ") && msg.contains("bytes planned"),
            "names received and planned bytes: {msg}"
        );
    }
}
