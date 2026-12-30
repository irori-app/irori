//! The download engine: builds files from chunks with bounded parallelism,
//! resumes interrupted work and verifies everything it writes.

mod assemble;
mod journal;
mod segmented;
mod stream;
mod support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use futures::future::BoxFuture;
use tokio_util::sync::CancellationToken;

use self::journal::Journal;
pub use self::segmented::partial_bytes;
use self::segmented::{SEGMENT_MIN_SIZE, SEGMENT_TARGET_SIZE};
pub use self::support::SharedRateLimiter;
use self::support::{
    ChunkCache, Signing, Waiting, check_free_space, disk_sizes, ensure_file_write_safe,
    is_disk_full,
};
use crate::adapt::{self, Gate, Hosts, Signals, Slump, Tuner, Window, classify};
use crate::path;
use crate::plan::FileEntry;
use crate::progress::{INTERVAL, Meter, ProgressFn, Stats};

/// Supplies short-lived download addresses for chunks (stores whose CDN
/// needs per-chunk signatures). Called with up to [`SIGN_BATCH`] chunk keys
/// in download order; returns key → URL.
pub trait UrlSigner: Send + Sync {
    fn sign<'a>(&'a self, keys: &'a [String]) -> BoxFuture<'a, Result<HashMap<String, String>>>;
}

/// Chunk keys signed per [`UrlSigner::sign`] call.
pub const SIGN_BATCH: usize = 50;

/// A shared [`UrlSigner`].
#[derive(Clone)]
pub struct Signer(pub Arc<dyn UrlSigner>);

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Signer")
    }
}

/// Tuning of a download.
#[derive(Debug, Clone)]
pub struct Options {
    /// Most HTTP requests at once (0: up to 32). The engine measures how
    /// many make the download fastest and stays below this.
    pub workers: usize,
    /// Bandwidth cap in bytes per second (0: unlimited).
    pub max_bytes_per_sec: u64,
    /// Records finished files so a resumed download skips them without
    /// hashing. Deleted when the download completes.
    pub journal: Option<PathBuf>,
    /// Memory for chunks shared by several files (0: 256 MiB).
    pub cache_bytes: u64,
    /// Attempts after the first when a server sends damaged data or
    /// refuses a signed address. Dropped connections, stalls and busy
    /// servers are retried until the download is cancelled.
    pub retries: u32,
    /// Signs chunk addresses instead of using [`crate::plan::Chunk::urls`].
    pub signer: Option<Signer>,
    /// Shared dynamic bandwidth limiter (takes precedence over
    /// [`Self::max_bytes_per_sec`] when set, allowing live speed changes).
    pub rate_limiter: Option<SharedRateLimiter>,
    /// Allow whole-file streams whose size is unknown (`0`) because the server
    /// did not announce `Content-Length`.
    pub allow_unknown_size: bool,
    /// Disable automatic size adoption on `OverBudget` and fail closed instead
    /// of re-probing a larger server-reported size.
    pub strict_budget: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            workers: 0,
            max_bytes_per_sec: 0,
            journal: None,
            cache_bytes: 0,
            retries: 5,
            signer: None,
            rate_limiter: None,
            allow_unknown_size: false,
            strict_budget: false,
        }
    }
}

/// What to put where.
#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    /// Install directory.
    pub root: &'a Path,
    /// Files to write (files already intact on disk are skipped).
    pub files: &'a [FileEntry],
    /// Paths deleted once every file is in place (files an update dropped).
    pub remove: &'a [String],
}

/// How a download ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finished {
    Done,
    Cancelled,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("cancelled")]
    Cancelled,
    #[error("the server answered {status} for {url}")]
    Status {
        status: reqwest::StatusCode,
        url: String,
    },
    #[error("network error: {0}")]
    Network(reqwest::Error),
    /// The connection stalled or closed early.
    #[error("{0}")]
    Interrupted(String),
    /// Stopped to continue on a new connection ([`Ctx::replace_connections`]).
    #[error("continuing on a new connection")]
    Recycled,
    #[error("{0}")]
    Corrupt(String),
    /// The server sent more bytes than the plan allows: either the plan's
    /// size is stale or the object changed. Carries both numbers so the
    /// next probe can adopt the server's size instead of retrying blindly.
    #[error("the server sent more data than expected (got {received} of {planned} bytes planned)")]
    OverBudget { planned: u64, received: u64 },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<reqwest::Error> for Error {
    /// Without the address: signed CDN addresses are credentials.
    fn from(e: reqwest::Error) -> Self {
        Self::Network(e.without_url())
    }
}

/// How a failed request is retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The connection or a busy server: retried until cancelled.
    Transient,
    /// Damaged data: retried [`Options::retries`] times.
    Corrupt,
    /// Retrying cannot help.
    Fatal,
    /// Stopped on purpose: continued right away, not the server's fault.
    Recycled,
}

impl Error {
    fn kind(&self) -> Kind {
        match self {
            Error::Status { status, .. }
                if status.is_server_error()
                    || *status == reqwest::StatusCode::REQUEST_TIMEOUT
                    || *status == reqwest::StatusCode::TOO_MANY_REQUESTS =>
            {
                Kind::Transient
            }
            Error::Network(e) if e.is_builder() || e.is_redirect() => Kind::Fatal,
            Error::Network(_) | Error::Interrupted(_) => Kind::Transient,
            Error::Corrupt(_) | Error::OverBudget { .. } => Kind::Corrupt,
            Error::Recycled => Kind::Recycled,
            Error::Status { .. } | Error::Cancelled | Error::Io(_) | Error::Other(_) => Kind::Fatal,
        }
    }
}

/// A connection that delivers nothing (or a trickle) for this long is
/// dropped for another server.
pub(crate) const STALL: Duration = if cfg!(test) {
    Duration::from_millis(400)
} else {
    Duration::from_secs(8)
};
/// How long one batch of chunk addresses may take to sign before it is
/// retried like a dropped connection.
const SIGN_TIMEOUT: Duration = if cfg!(test) {
    Duration::from_millis(400)
} else {
    Duration::from_secs(30)
};
/// The first wait after a failure; it doubles per failure up to a minute.
const BACKOFF: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_millis(500)
};
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// How often the number of requests at once is tuned.
const TUNE_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(2)
};
/// Files hashed at once while checking what is already on disk.
const CHECKERS: usize = 4;
/// Grace window on cancel so active writers flush, sync, and checkpoint.
const CANCEL_DRAIN: Duration = Duration::from_secs(5);

/// Download `job`. Files already intact are skipped, partial whole-file
/// downloads resume, and every file is checked against its digest before it
/// replaces the installed one.
pub async fn download(
    client: &reqwest::Client,
    job: Job<'_>,
    opts: &Options,
    progress: ProgressFn,
    cancel: &CancellationToken,
) -> Result<Finished> {
    for f in job.files {
        if path::normalize(&f.path)? != f.path {
            bail!("file path {:?} is not normalised", f.path);
        }
        let root = job.root.to_path_buf();
        let rel = f.path.clone();
        irori_core::task::spawn_blocking(move || ensure_file_write_safe(&root, &rel)).await??;
    }
    let checkpoints = match &opts.journal {
        Some(p) => Some(Journal::peek_checkpoints(p).await?),
        None => None,
    };
    let (on_disk, partial_credit) = disk_sizes(job.root, job.files, checkpoints.as_ref()).await?;
    check_free_space(job.root, job.files, &on_disk, &partial_credit)?;
    let root_existed = tokio::fs::try_exists(job.root).await.unwrap_or(false);
    tokio::fs::create_dir_all(job.root)
        .await
        .with_context(|| format!("Could not create {}", job.root.display()))?;
    let journal = match &opts.journal {
        Some(p) => match Journal::open(p).await {
            Ok(j) => Some(j),
            Err(e) => {
                if !root_existed {
                    let _ = tokio::fs::remove_dir(job.root).await;
                }
                return Err(e);
            }
        },
        None => None,
    };

    let total = job.files.iter().map(|f| f.size).sum();
    let stats = Arc::new(Stats::new(total));
    let max = if opts.workers == 0 {
        adapt::DEFAULT_MAX
    } else {
        opts.workers
    };
    let tuner = Tuner::new(max);
    let caller_cancel = cancel;
    let cancel = caller_cancel.child_token();
    let limiter = opts.rate_limiter.clone().or_else(|| {
        (opts.max_bytes_per_sec > 0).then(|| SharedRateLimiter::new(opts.max_bytes_per_sec))
    });
    let ctx = Arc::new(Ctx {
        client: client.clone(),
        root: job.root.to_path_buf(),
        requests: Gate::new(tuner.limit()),
        assemble_slots: tokio::sync::Semaphore::new(max.min(8)),
        max_workers: max,
        hosts: Hosts::default(),
        limiter,
        cache: ChunkCache::new(
            job.files,
            if opts.cache_bytes == 0 {
                256 << 20
            } else {
                opts.cache_bytes
            },
        ),
        stats: stats.clone(),
        cancel: cancel.clone(),
        journal,
        retries: opts.retries,
        signing: opts
            .signer
            .as_ref()
            .map(|s| Signing::new(s.0.clone(), job.files)),
        prefetch: (max / 4).clamp(4, 8),
        recycle: Recycle::default(),
        allow_unknown_size: opts.allow_unknown_size,
        strict_budget: opts.strict_budget,
        segment_min_size: SEGMENT_MIN_SIZE,
        segment_target_size: SEGMENT_TARGET_SIZE,
        sparse_fn: irori_core_io::fs_part::set_sparse_if_supported,
    });

    // Owned items keep the future `Send` (borrowing closures trip up
    // higher-ranked lifetime inference).
    let files: Arc<[FileEntry]> = job.files.into();
    let work = {
        let ctx = ctx.clone();
        async move {
            let pending = ctx.check_existing(&files, &on_disk).await?;
            let stream_cancel = ctx.cancel.clone();
            let map_ctx = ctx.clone();
            let mut in_flight = futures::stream::iter(pending)
                .take_while(move |_| futures::future::ready(!stream_cancel.is_cancelled()))
                .map(move |i| {
                    let (ctx, files) = (map_ctx.clone(), files.clone());
                    async move { ctx.process_file(&files[i]).await }
                })
                .buffer_unordered(max);
            let mut first_err: Option<Error> = None;
            while let Some(res) = in_flight.next().await {
                if let Err(e) = res {
                    match (&first_err, &e) {
                        (None, _) => first_err = Some(e),
                        (Some(Error::Cancelled), err) if !matches!(err, Error::Cancelled) => {
                            first_err = Some(e);
                        }
                        _ => {}
                    }
                    if !ctx.cancel.is_cancelled() {
                        ctx.cancel.cancel();
                    }
                }
            }
            match first_err {
                Some(e) => Err(e),
                None if ctx.cancel.is_cancelled() => Err(Error::Cancelled),
                None => Ok(()),
            }
        }
    };
    let result = with_progress(stats, progress, async {
        tokio::pin!(work);
        let tune_fut = tune(&ctx, tuner);
        tokio::pin!(tune_fut);
        tokio::select! {
            biased;
            r = &mut work => r,
            // Allow active workers up to CANCEL_DRAIN to flush, sync_data,
            // and record PartCheckpoints before forcing shutdown.
            () = caller_cancel.cancelled() => {
                let _ = tokio::time::timeout(CANCEL_DRAIN, &mut work).await;
                Err(Error::Cancelled)
            }
            () = &mut tune_fut => unreachable!("tuning never ends"),
        }
    })
    .await;
    match result {
        Ok(()) => {}
        Err(_) if caller_cancel.is_cancelled() => return Ok(Finished::Cancelled),
        Err(e) => {
            cancel.cancel();
            if !root_existed {
                let _ = tokio::fs::remove_dir(job.root).await;
            }
            if is_disk_full(&e) {
                bail!(
                    "Not enough free disk space in {}: free up space and retry",
                    job.root.display()
                );
            }
            return Err(anyhow::Error::from(e).context("Download failed"));
        }
    }

    for rel in job.remove {
        let rel = path::normalize(rel)?;
        let root = job.root.to_path_buf();
        let check_rel = PathBuf::from(&rel);
        irori_core::task::spawn_blocking(move || {
            irori_core_io::archive_guard::ensure_no_symlinks(&root, &check_rel)
        })
        .await??;
        let p = path::join(job.root, &rel);
        match tokio::fs::remove_file(&p).await {
            Ok(()) => path::prune_empty_parents(job.root, &rel),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("removing {}: {e}", p.display()),
        }
    }
    if let Some(journal) = &opts.journal
        && let Err(e) = tokio::fs::remove_file(journal).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing {}: {e}", journal.display());
    }
    Ok(Finished::Done)
}

/// Run `fut`, reporting progress on a timer and once at the end.
pub(crate) async fn with_progress<F: std::future::Future>(
    stats: Arc<Stats>,
    sink: ProgressFn,
    fut: F,
) -> F::Output {
    let mut meter = Meter::new(stats);
    let mut tick = tokio::time::interval(INTERVAL);
    tokio::pin!(fut);
    loop {
        tokio::select! {
            out = &mut fut => {
                sink(meter.sample());
                return out;
            }
            _ = tick.tick() => sink(meter.sample()),
        }
    }
}

/// Size the request gate to what the connection takes, and tell what
/// holds the download back. Runs until dropped.
async fn tune(ctx: &Ctx, mut tuner: Tuner) {
    use std::sync::atomic::Ordering::Relaxed;
    let stats = &ctx.stats;
    let snapshot = || {
        (
            stats.received.load(Relaxed),
            stats.failures.load(Relaxed),
            stats.net_wait_us.load(Relaxed),
            stats.disk_wait_us.load(Relaxed),
        )
    };
    let mut last = (Instant::now(), snapshot());
    // A verdict shows once two windows in a row agree.
    let mut candidate = None;
    let mut slump = Slump::default();
    loop {
        tokio::time::sleep(TUNE_EVERY).await;
        let now = (Instant::now(), snapshot());
        let secs = now.0.duration_since(last.0).as_secs_f64().max(0.001);
        let (received, failures, net_us, disk_us) = (
            now.1.0 - last.1.0,
            now.1.1 - last.1.1,
            now.1.2 - last.1.2,
            now.1.3 - last.1.3,
        );
        last = now;
        let rate = received as f64 / secs;
        let contended = ctx.requests.take_contended();
        let limit = ctx
            .limiter
            .as_ref()
            .map(SharedRateLimiter::limit)
            .filter(|&l| l > 0);
        let throttled =
            stats.throttling.load(Relaxed) > 0 || limit.is_some_and(|l| rate >= l as f64 * 0.85);
        let n = tuner.step(Window {
            rate,
            failures,
            contended,
            throttled,
        });
        ctx.requests.set_limit(n);
        let verdict = if throttled {
            Some(irori_core::Bottleneck::SpeedLimit)
        } else {
            classify(Signals {
                rate,
                failures,
                backing_off: stats.backing_off.load(Relaxed),
                limit,
                net_wait: Duration::from_micros(net_us),
                disk_wait: Duration::from_micros(disk_us),
                contended,
                capped: tuner.capped(),
            })
        };
        let steady = !throttled && verdict != Some(irori_core::Bottleneck::Disk);
        if slump.observe(now.0, rate, ctx.requests.active(), steady) {
            tracing::info!(
                "the download slowed down to {:.0} KiB/s; continuing on new connections",
                rate / 1024.0
            );
            ctx.replace_connections(n);
        }
        if verdict == candidate {
            stats.set_bottleneck(verdict);
        }
        candidate = verdict;
    }
}

struct Ctx {
    client: reqwest::Client,
    root: PathBuf,
    /// Requests at once, sized by [`tune`].
    requests: Gate,
    /// Caps concurrent multi-chunk `assemble` writers so small streams are not starved.
    assemble_slots: tokio::sync::Semaphore,
    /// Maximum worker concurrency configured for this download.
    max_workers: usize,
    hosts: Hosts,
    limiter: Option<SharedRateLimiter>,
    cache: ChunkCache,
    stats: Arc<Stats>,
    cancel: CancellationToken,
    journal: Option<Journal>,
    retries: u32,
    signing: Option<Signing>,
    /// Chunks fetched ahead of the one being written, per file.
    prefetch: usize,
    recycle: Recycle,
    allow_unknown_size: bool,
    strict_budget: bool,
    segment_min_size: u64,
    segment_target_size: u64,
    sparse_fn: fn(&std::fs::File) -> bool,
}

/// Connections being replaced after the download slumped ([`Slump`]).
#[derive(Default)]
struct Recycle {
    /// Bumped per replacement: a stream begun before it stops and resumes.
    generation: std::sync::atomic::AtomicU64,
    /// Requests still to ask the server to close their connection after
    /// answering, so the pool opens new ones.
    to_close: std::sync::atomic::AtomicU64,
}

impl Ctx {
    /// Move the download to new connections: streams stop and resume on
    /// one, the next `connections` requests close theirs after answering
    /// (HTTP/2 keeps its one connection: the header doesn't apply there),
    /// and every server is measured again. Requests in flight finish.
    fn replace_connections(&self, connections: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        self.recycle.to_close.store(connections as u64, Relaxed);
        self.recycle.generation.fetch_add(1, Relaxed);
        self.hosts.forget_rates();
    }

    fn generation(&self) -> u64 {
        self.recycle
            .generation
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn check_cancel(&self) -> Result<(), Error> {
        if self.cancel.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Wait out failure number `failures` (1-based) of a request.
    async fn backoff(&self, failures: u32) -> Result<(), Error> {
        self.backoff_cancellable(failures, &self.cancel).await
    }

    async fn backoff_cancellable(
        &self,
        failures: u32,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        let delay = BACKOFF
            .saturating_mul(1 << failures.min(8))
            .min(MAX_BACKOFF);
        let _waiting = Waiting::new(&self.stats.backing_off);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            _ = tokio::time::sleep(delay) => Ok(()),
        }
    }

    /// Wait for the speed limit to allow `n` more bytes; returns the wait.
    async fn throttle(&self, n: usize) -> Result<Duration, Error> {
        self.throttle_cancellable(n, &self.cancel).await
    }

    async fn throttle_cancellable(
        &self,
        n: usize,
        cancel: &CancellationToken,
    ) -> Result<Duration, Error> {
        let Some(limiter) = &self.limiter else {
            return Ok(Duration::ZERO);
        };
        let wait = limiter.reserve(n as u64);
        if wait.is_zero() {
            return Ok(wait);
        }
        let _waiting = Waiting::new(&self.stats.throttling);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            _ = tokio::time::sleep(wait) => Ok(wait),
        }
    }

    /// Note how a request to `url` that ran for `elapsed` ended.
    fn score<T>(&self, url: &str, result: &Result<T, Error>, bytes: u64, elapsed: Duration) {
        match result {
            Ok(_) => self.hosts.record_ok(url, bytes, elapsed),
            Err(e) => self.score_err(url, e),
        }
    }

    fn score_err(&self, url: &str, e: &Error) {
        match e.kind() {
            Kind::Transient => {
                self.hosts.record_failure(url);
                self.stats.add_failure();
            }
            Kind::Corrupt => self.hosts.record_failure(url),
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) struct TestSegmentConfig {
    pub min_size: u64,
    pub target_size: u64,
    pub sparse_fn: fn(&std::fs::File) -> bool,
}

#[cfg(test)]
pub(crate) async fn download_with_test_config(
    client: &reqwest::Client,
    job: Job<'_>,
    opts: &Options,
    progress: ProgressFn,
    cancel: &CancellationToken,
    seg: TestSegmentConfig,
) -> Result<Finished> {
    let checkpoints = match &opts.journal {
        Some(p) => Some(Journal::peek_checkpoints(p).await?),
        None => None,
    };
    let (on_disk, partial_credit) = disk_sizes(job.root, job.files, checkpoints.as_ref()).await?;
    check_free_space(job.root, job.files, &on_disk, &partial_credit)?;
    tokio::fs::create_dir_all(job.root).await?;
    let journal = match &opts.journal {
        Some(p) => Some(Journal::open(p).await?),
        None => None,
    };
    let total = job.files.iter().map(|f| f.size).sum();
    let stats = Arc::new(Stats::new(total));
    let max = if opts.workers == 0 {
        adapt::DEFAULT_MAX
    } else {
        opts.workers
    };
    let tuner = Tuner::new(max);
    let caller_cancel = cancel;
    let cancel = caller_cancel.child_token();
    let limiter = opts.rate_limiter.clone().or_else(|| {
        (opts.max_bytes_per_sec > 0).then(|| SharedRateLimiter::new(opts.max_bytes_per_sec))
    });
    let ctx = Arc::new(Ctx {
        client: client.clone(),
        root: job.root.to_path_buf(),
        requests: Gate::new(tuner.limit()),
        assemble_slots: tokio::sync::Semaphore::new(max.min(8)),
        max_workers: max,
        hosts: Hosts::default(),
        limiter,
        cache: ChunkCache::new(job.files, 64 << 20),
        stats: stats.clone(),
        cancel: cancel.clone(),
        journal,
        retries: opts.retries,
        signing: opts
            .signer
            .as_ref()
            .map(|s| Signing::new(s.0.clone(), job.files)),
        prefetch: (max / 4).clamp(4, 8),
        recycle: Recycle::default(),
        allow_unknown_size: opts.allow_unknown_size,
        strict_budget: opts.strict_budget,
        segment_min_size: seg.min_size,
        segment_target_size: seg.target_size,
        sparse_fn: seg.sparse_fn,
    });
    let files: Arc<[FileEntry]> = job.files.into();
    let work = {
        let ctx = ctx.clone();
        async move {
            let pending = ctx.check_existing(&files, &on_disk).await?;
            for i in pending {
                if ctx.cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                ctx.process_file(&files[i]).await?;
            }
            if ctx.cancel.is_cancelled() {
                Err(Error::Cancelled)
            } else {
                Ok(())
            }
        }
    };
    let result = Box::pin(with_progress(stats, progress, async {
        tokio::pin!(work);
        let tune_fut = tune(&ctx, tuner);
        tokio::pin!(tune_fut);
        tokio::select! {
            biased;
            r = &mut work => r,
            () = caller_cancel.cancelled() => {
                let _ = tokio::time::timeout(CANCEL_DRAIN, &mut work).await;
                Err(Error::Cancelled)
            }
            () = &mut tune_fut => unreachable!(),
        }
    }))
    .await;
    match result {
        Ok(()) => Ok(Finished::Done),
        Err(_) if caller_cancel.is_cancelled() => Ok(Finished::Cancelled),
        Err(e) => Err(anyhow::Error::from(e)),
    }
}
