//! Session-authenticated `127.0.0.1` loopback HTTP/1.1 proxy and bounded 48 MB
//! RAM LRU segment cache for HLS store trailers.
//!
//! Only pre-registered playlists and pre-validated `https://` segment URLs
//! discovered from parsed HLS playlists are served; all outbound HTTPS flows
//! through the shared warm `reqwest::Client` (enforcing `Work offline`).

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use futures::StreamExt as _;
use parking_lot::Mutex;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::disk_cache;
use crate::stream::{SegmentPayload, StreamReader, StreamingSegment};
use crate::{MediaPlaylist, http_client};

const MAX_SEGMENT_CACHE_BYTES: usize = 48 * 1024 * 1024;
const MAX_REGISTERED_PLAYLISTS: usize = 64;
const MAX_REGISTERED_SEGMENTS: usize = 2048;

#[derive(Debug, Clone)]
struct SegmentEntry {
    url: String,
    cacheable: bool,
    /// Persist lead segments (`init` + first playable chunk) in the bounded
    /// 64 MiB disk cache so cold restarts also start in ~0.25 s.
    persist_lead: bool,
    /// Up to two upcoming segment URLs in the same playlist, prefetched in
    /// the background as soon as this segment is requested so playback never
    /// stalls at segment boundaries.
    next: Vec<String>,
}

struct CacheEntry {
    data: SegmentPayload,
    last_used: u64,
    last_used_at: Instant,
}

pub(crate) struct SegmentCache {
    entries: HashMap<String, CacheEntry>,
    total_bytes: usize,
    tick: u64,
}

impl SegmentCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            tick: 0,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn get(&mut self, url: &str) -> Option<SegmentPayload> {
        self.get_at(url, Instant::now())
    }

    pub(crate) fn get_at(&mut self, url: &str, now: Instant) -> Option<SegmentPayload> {
        let entry = self.entries.get_mut(url)?;
        self.tick = self.tick.wrapping_add(1);
        entry.last_used = self.tick;
        entry.last_used_at = now;
        Some(entry.data.clone())
    }

    pub(crate) fn insert(&mut self, url: String, data: SegmentPayload) {
        self.insert_with_budget_at(url, data, MAX_SEGMENT_CACHE_BYTES, Instant::now());
    }

    #[cfg(test)]
    pub(crate) fn insert_with_budget(&mut self, url: String, data: SegmentPayload, budget: usize) {
        self.insert_with_budget_at(url, data, budget, Instant::now());
    }

    pub(crate) fn insert_with_budget_at(
        &mut self,
        url: String,
        data: SegmentPayload,
        budget: usize,
        now: Instant,
    ) {
        let len = data.len();
        if len > budget {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(old) = self.entries.insert(
            url,
            CacheEntry {
                data,
                last_used: tick,
                last_used_at: now,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(old.data.len());
        }
        self.total_bytes += len;
        while self.total_bytes > budget {
            let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&evict_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.data.len());
            }
        }
    }

    /// Evict entries whose `last_used_at` is at least `keep_recent` older than
    /// `now` unless `keep_url(url)` returns `true` (e.g. active `in_flight`
    /// streams). Returns the number of payload bytes freed.
    pub(crate) fn clear_older_than(
        &mut self,
        now: Instant,
        keep_recent: Duration,
        mut keep_url: impl FnMut(&str) -> bool,
    ) -> usize {
        let before = self.total_bytes;
        self.entries.retain(|url, entry| {
            keep_url(url) || now.saturating_duration_since(entry.last_used_at) < keep_recent
        });
        self.total_bytes = self.entries.values().map(|e| e.data.len()).sum();
        if self.entries.is_empty() {
            self.entries.shrink_to_fit();
        }
        before.saturating_sub(self.total_bytes)
    }
}

pub(crate) enum SegmentSource {
    Ready(SegmentPayload),
    Stream(StreamReader),
}

pub(crate) struct ProxyState {
    pub(crate) token: String,
    #[cfg(test)]
    allow_loopback_http: bool,
    next_playlist_id: AtomicU64,
    next_segment_id: AtomicU64,
    playlists: Mutex<HashMap<u64, String>>,
    playlist_order: Mutex<VecDeque<u64>>,
    segments: Mutex<HashMap<u64, SegmentEntry>>,
    segment_order: Mutex<VecDeque<u64>>,
    url_to_segment: Mutex<HashMap<String, u64>>,
    pub(crate) cache: Mutex<SegmentCache>,
    in_flight: Mutex<HashMap<String, Arc<StreamingSegment>>>,
    last_activity: Mutex<Option<Instant>>,
}

pub(crate) struct LocalProxy {
    pub(crate) addr: SocketAddr,
    pub(crate) state: Arc<ProxyState>,
}

impl ProxyState {
    fn new_instance(#[cfg(test)] allow_loopback_http: bool) -> Arc<Self> {
        Arc::new(Self {
            token: uuid::Uuid::new_v4().simple().to_string(),
            #[cfg(test)]
            allow_loopback_http,
            next_playlist_id: AtomicU64::new(1),
            next_segment_id: AtomicU64::new(1),
            playlists: Mutex::new(HashMap::new()),
            playlist_order: Mutex::new(VecDeque::new()),
            segments: Mutex::new(HashMap::new()),
            segment_order: Mutex::new(VecDeque::new()),
            url_to_segment: Mutex::new(HashMap::new()),
            cache: Mutex::new(SegmentCache::new()),
            in_flight: Mutex::new(HashMap::new()),
            last_activity: Mutex::new(None),
        })
    }

    fn touch_activity(&self) {
        *self.last_activity.lock() = Some(Instant::now());
    }

    fn has_recent_activity(&self, now: Instant, keep_recent: Duration) -> bool {
        self.last_activity
            .lock()
            .is_some_and(|at| now.saturating_duration_since(at) < keep_recent)
    }

    /// Release stale cached RAM segments older than `keep_recent` while
    /// preserving any active `in_flight` streams and recent playback segments.
    /// When completely idle, also drops registered playlists and segment
    /// lookup tables, re-checking activity under each table lock.
    pub(crate) fn clear_volatile_at(&self, now: Instant, keep_recent: Duration) -> bool {
        let (in_flight_empty, cache_empty) = {
            let in_flight = self.in_flight.lock();
            let mut cache = self.cache.lock();
            let _freed =
                cache.clear_older_than(now, keep_recent, |url| in_flight.contains_key(url));
            (in_flight.is_empty(), cache.is_empty())
        };
        if !in_flight_empty || !cache_empty || self.has_recent_activity(now, keep_recent) {
            return false;
        }
        {
            let mut pls = self.playlists.lock();
            let mut order = self.playlist_order.lock();
            if self.has_recent_activity(now, keep_recent) {
                return false;
            }
            pls.clear();
            pls.shrink_to_fit();
            order.clear();
            order.shrink_to_fit();
        }
        {
            let mut by_url = self.url_to_segment.lock();
            let mut segs = self.segments.lock();
            let mut order = self.segment_order.lock();
            if self.has_recent_activity(now, keep_recent) {
                return false;
            }
            by_url.clear();
            by_url.shrink_to_fit();
            segs.clear();
            segs.shrink_to_fit();
            order.clear();
            order.shrink_to_fit();
        }
        true
    }

    fn validate_segment_url(&self, url: &str) -> Result<()> {
        if url.starts_with("https://") {
            return Ok(());
        }
        #[cfg(test)]
        if self.allow_loopback_http && url.starts_with("http://127.0.0.1:") {
            return Ok(());
        }
        bail!("segment must use HTTPS");
    }
}

static PROXY_STATE: OnceLock<Arc<ProxyState>> = OnceLock::new();

pub(crate) fn proxy_state() -> &'static Arc<ProxyState> {
    PROXY_STATE.get_or_init(|| {
        #[cfg(test)]
        {
            ProxyState::new_instance(false)
        }
        #[cfg(not(test))]
        {
            ProxyState::new_instance()
        }
    })
}

pub(crate) fn try_proxy_state() -> Option<&'static Arc<ProxyState>> {
    PROXY_STATE.get()
}

async fn bind_proxy(state: Arc<ProxyState>) -> Result<LocalProxy> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let server_state = Arc::clone(&state);
    irori_core::task::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let st = Arc::clone(&server_state);
            irori_core::task::spawn(async move {
                if let Err(err) = serve_conn(stream, st).await {
                    tracing::debug!("HLS loopback connection closed: {err:#}");
                }
            });
        }
    });
    Ok(LocalProxy { addr, state })
}

pub(crate) async fn ensure_proxy() -> Result<&'static LocalProxy> {
    static PROXY: tokio::sync::OnceCell<LocalProxy> = tokio::sync::OnceCell::const_new();
    PROXY
        .get_or_try_init(|| bind_proxy(Arc::clone(proxy_state())))
        .await
}

#[cfg(test)]
pub(crate) async fn start_test_proxy() -> Result<LocalProxy> {
    bind_proxy(ProxyState::new_instance(true)).await
}

fn segment_ext(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    match path.rsplit_once('.').map(|(_, e)| e) {
        Some(e) if e.eq_ignore_ascii_case("ts") => "ts",
        Some(e) if e.eq_ignore_ascii_case("mp4") => "mp4",
        Some(e) if e.eq_ignore_ascii_case("m4a") => "m4a",
        Some(e) if e.eq_ignore_ascii_case("m4v") => "m4v",
        Some(e) if e.eq_ignore_ascii_case("aac") => "aac",
        Some(e) if e.eq_ignore_ascii_case("fmp4") => "fmp4",
        _ => "m4s",
    }
}

impl ProxyState {
    pub(crate) fn register_segment(
        &self,
        url: &str,
        cacheable: bool,
        persist_lead: bool,
        next: Vec<String>,
    ) -> u64 {
        let mut by_url = self.url_to_segment.lock();
        self.touch_activity();
        if let Some(&id) = by_url.get(url) {
            if let Some(entry) = self.segments.lock().get_mut(&id) {
                if cacheable {
                    entry.cacheable = true;
                }
                if persist_lead {
                    entry.persist_lead = true;
                }
                if !next.is_empty() {
                    entry.next = next;
                }
            }
            return id;
        }
        let id = self.next_segment_id.fetch_add(1, Ordering::Relaxed);
        by_url.insert(url.to_string(), id);
        let mut segs = self.segments.lock();
        let mut order = self.segment_order.lock();
        segs.insert(
            id,
            SegmentEntry {
                url: url.to_string(),
                cacheable,
                persist_lead,
                next,
            },
        );
        order.push_back(id);
        while order.len() > MAX_REGISTERED_SEGMENTS {
            if let Some(old_id) = order.pop_front()
                && let Some(old) = segs.remove(&old_id)
            {
                by_url.remove(&old.url);
            }
        }
        id
    }

    pub(crate) fn register_playlist(&self, body: String) -> u64 {
        let id = self.next_playlist_id.fetch_add(1, Ordering::Relaxed);
        let mut pls = self.playlists.lock();
        let mut order = self.playlist_order.lock();
        self.touch_activity();
        pls.insert(id, body);
        order.push_back(id);
        while order.len() > MAX_REGISTERED_PLAYLISTS {
            if let Some(old) = order.pop_front() {
                pls.remove(&old);
            }
        }
        id
    }

    pub(crate) fn render_playlist(&self, media: &MediaPlaylist, skip: usize) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("#EXTM3U\n#EXT-X-VERSION:7\n");
        out.push_str(&format!(
            "#EXT-X-TARGETDURATION:{}\n",
            media.target_duration
        ));
        out.push_str("#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n");
        let tail = media.segments.get(skip..).unwrap_or(&[]);
        if let Some(map_url) = &media.map_uri {
            let init_ahead: Vec<String> = tail.iter().take(2).map(|s| s.uri.clone()).collect();
            let sid = self.register_segment(map_url, true, true, init_ahead);
            let ext = segment_ext(map_url);
            out.push_str(&format!(
                "#EXT-X-MAP:URI=\"/{}/s/{sid}.{ext}\"\n",
                self.token
            ));
        }
        for (idx, seg) in tail.iter().enumerate() {
            let ahead: Vec<String> = tail
                .iter()
                .skip(idx + 1)
                .take(2)
                .map(|s| s.uri.clone())
                .collect();
            let sid = self.register_segment(&seg.uri, true, idx == 0, ahead);
            let ext = segment_ext(&seg.uri);
            out.push_str(&format!("#EXTINF:{:.3},\n", seg.duration));
            out.push_str(&format!("/{}/s/{sid}.{ext}\n", self.token));
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    pub(crate) async fn open_segment(
        self: &Arc<Self>,
        url: &str,
        cacheable: bool,
        persist_lead: bool,
    ) -> SegmentSource {
        self.touch_activity();
        if let Some(hit) = self.cache.lock().get(url) {
            return SegmentSource::Ready(hit);
        }
        {
            let in_flight = self.in_flight.lock();
            if let Some(existing) = in_flight.get(url) {
                return SegmentSource::Stream(existing.attach_reader(cacheable, persist_lead));
            }
        }
        if persist_lead && let Some(disk_hit) = disk_cache::read_lead(url).await {
            if cacheable {
                self.cache.lock().insert(url.to_string(), disk_hit.clone());
            }
            return SegmentSource::Ready(disk_hit);
        }

        // Atomically re-check cache and in_flight before spawning a new producer.
        let seg = {
            let mut in_flight = self.in_flight.lock();
            if let Some(hit) = self.cache.lock().get(url) {
                return SegmentSource::Ready(hit);
            }
            if let Some(existing) = in_flight.get(url) {
                return SegmentSource::Stream(existing.attach_reader(cacheable, persist_lead));
            }
            let created = Arc::new(StreamingSegment::new(cacheable, persist_lead));
            in_flight.insert(url.to_string(), Arc::clone(&created));
            created
        };

        let producer_state = Arc::clone(self);
        let producer_url = url.to_string();
        let producer_seg = Arc::clone(&seg);
        irori_core::task::spawn(async move {
            run_upstream_producer(producer_state, producer_url, producer_seg).await;
        });

        SegmentSource::Stream(StreamReader::new(seg))
    }

    pub(crate) async fn fetch_segment(
        self: &Arc<Self>,
        url: &str,
        cacheable: bool,
        persist_lead: bool,
    ) -> Result<SegmentPayload> {
        match self.open_segment(url, cacheable, persist_lead).await {
            SegmentSource::Ready(bytes) => Ok(bytes),
            SegmentSource::Stream(reader) => reader.wait_complete().await,
        }
    }
}

async fn run_upstream_producer(state: Arc<ProxyState>, url: String, seg: Arc<StreamingSegment>) {
    if let Err(err) = stream_upstream_into(&state, &url, &seg).await {
        let msg = format!("{err:#}");
        {
            let mut in_flight = state.in_flight.lock();
            in_flight.remove(&url);
            seg.mark_failed_if_active(msg);
        }
        seg.notify_waiters();
    }
}

fn try_abandon_stream(state: &ProxyState, url: &str, seg: &StreamingSegment) -> bool {
    if seg.is_still_needed() {
        return false;
    }
    let abandoned = {
        let mut in_flight = state.in_flight.lock();
        if seg.mark_abandoned_if_unused() {
            in_flight.remove(url);
            true
        } else {
            false
        }
    };
    if abandoned {
        seg.notify_waiters();
    }
    abandoned
}

async fn stream_upstream_into(state: &ProxyState, url: &str, seg: &StreamingSegment) -> Result<()> {
    state.validate_segment_url(url)?;
    irori_core_io::net::ensure_online()?;

    let resp = http_client().get(url).send().await?.error_for_status()?;
    if try_abandon_stream(state, url, seg) {
        return Ok(());
    }
    let content_length = resp.content_length();
    seg.set_headers(content_length);

    let mut stream = resp.bytes_stream();
    let mut total_bytes: usize = 0;

    while let Some(item) = stream.next().await {
        if try_abandon_stream(state, url, seg) {
            return Ok(());
        }
        let chunk = item?;
        if chunk.is_empty() {
            continue;
        }
        total_bytes = total_bytes
            .checked_add(chunk.len())
            .ok_or_else(|| anyhow::anyhow!("HLS segment size overflow"))?;
        seg.push_chunk(Arc::from(chunk.as_ref()), total_bytes);
    }

    if let Some(expected) = content_length
        && (total_bytes as u64) != expected
    {
        bail!("upstream segment truncated: expected {expected} bytes, got {total_bytes}");
    }

    let full = seg.build_payload();

    let should_persist = {
        let mut in_flight = state.in_flight.lock();
        let (cacheable, persist) = seg.completion_flags();
        if cacheable {
            state.cache.lock().insert(url.to_string(), full.clone());
        }
        in_flight.remove(url);
        // Publish completion only after RAM cache insertion and `in_flight`
        // cleanup so any reader observing `Done` / EOF sees the cached entry.
        seg.mark_done(full.clone());
        persist
    };
    seg.notify_waiters();

    if should_persist {
        disk_cache::spawn_write_lead(url.to_string(), full);
    }
    Ok(())
}

async fn write_response(
    writer: &mut tokio::net::tcp::WriteHalf<'_>,
    status: &str,
    content_type: &str,
    body: &[u8],
    close: bool,
) -> Result<()> {
    let conn = if close { "close" } else { "keep-alive" };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: {conn}\r\n\r\n",
        body.len()
    );
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(body).await?;
    writer.flush().await?;
    Ok(())
}

async fn write_payload_response(
    writer: &mut tokio::net::tcp::WriteHalf<'_>,
    content_type: &str,
    payload: &SegmentPayload,
    close: bool,
) -> Result<()> {
    let conn = if close { "close" } else { "keep-alive" };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: {conn}\r\n\r\n",
        payload.len()
    );
    writer.write_all(header.as_bytes()).await?;
    match payload {
        SegmentPayload::Contiguous(buf) => {
            writer.write_all(buf).await?;
        }
        SegmentPayload::Chunked { chunks, .. } => {
            for chunk in chunks.iter() {
                if !chunk.is_empty() {
                    writer.write_all(chunk).await?;
                }
            }
        }
    }
    writer.flush().await?;
    Ok(())
}

async fn stream_segment_response(
    writer: &mut tokio::net::tcp::WriteHalf<'_>,
    mut reader: StreamReader,
    close: bool,
) -> Result<()> {
    let content_length = match reader.wait_headers().await {
        Ok(len) => len,
        Err(err) => {
            tracing::debug!("HLS upstream segment error before headers: {err:#}");
            write_response(writer, "502 Bad Gateway", "text/plain", b"", close).await?;
            return Ok(());
        }
    };

    let conn = if close { "close" } else { "keep-alive" };
    match content_length {
        Some(len) => {
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {len}\r\nConnection: {conn}\r\n\r\n"
            );
            writer.write_all(header.as_bytes()).await?;
            writer.flush().await?;

            let mut batch: Vec<Arc<[u8]>> = Vec::new();
            let mut sent: u64 = 0;
            while reader.next_chunks(&mut batch).await? {
                for chunk in &batch {
                    writer.write_all(chunk).await?;
                    sent = sent.saturating_add(chunk.len() as u64);
                }
                writer.flush().await?;
            }
            if sent != len {
                bail!("HLS upstream truncated: expected {len} bytes, sent {sent}");
            }
        }
        None => {
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nTransfer-Encoding: chunked\r\nConnection: {conn}\r\n\r\n"
            );
            writer.write_all(header.as_bytes()).await?;
            writer.flush().await?;

            let mut batch: Vec<Arc<[u8]>> = Vec::new();
            while reader.next_chunks(&mut batch).await? {
                for chunk in &batch {
                    if chunk.is_empty() {
                        continue;
                    }
                    let prefix = format!("{:x}\r\n", chunk.len());
                    writer.write_all(prefix.as_bytes()).await?;
                    writer.write_all(chunk).await?;
                    writer.write_all(b"\r\n").await?;
                }
                writer.flush().await?;
            }
            writer.write_all(b"0\r\n\r\n").await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

async fn serve_conn(mut stream: TcpStream, state: Arc<ProxyState>) -> Result<()> {
    if let Err(err) = stream.set_nodelay(true) {
        tracing::debug!("HLS loopback set_nodelay failed: {err}");
    }
    let (read_half, mut write_half) = stream.split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();

    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let mut parts = line.split_whitespace();
        let is_get = parts.next() == Some("GET");
        let path = parts.next().unwrap_or("").to_string();

        let mut close = false;
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await?;
            if n == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("connection:") && lower.contains("close") {
                close = true;
            }
        }

        if !is_get {
            write_response(
                &mut write_half,
                "405 Method Not Allowed",
                "text/plain",
                b"",
                true,
            )
            .await?;
            return Ok(());
        }

        let Some(rest) = path
            .strip_prefix('/')
            .and_then(|p| p.strip_prefix(&state.token))
            .and_then(|p| p.strip_prefix('/'))
        else {
            write_response(&mut write_half, "404 Not Found", "text/plain", b"", true).await?;
            return Ok(());
        };

        if let Some(pid_raw) = rest
            .strip_prefix("p/")
            .and_then(|p| p.strip_suffix(".m3u8"))
            && let Ok(pid) = pid_raw.parse::<u64>()
        {
            state.touch_activity();
            let body = state.playlists.lock().get(&pid).cloned();
            match body {
                Some(pl) => {
                    write_response(
                        &mut write_half,
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        pl.as_bytes(),
                        close,
                    )
                    .await?;
                }
                None => {
                    write_response(&mut write_half, "404 Not Found", "text/plain", b"", close)
                        .await?;
                }
            }
        } else if let Some(sid_raw) = rest.strip_prefix("s/")
            && let Some(sid_part) = sid_raw.split('.').next()
            && let Ok(sid) = sid_part.parse::<u64>()
        {
            let entry = state.segments.lock().get(&sid).cloned();
            match entry {
                Some(seg) => {
                    for ahead_url in seg.next {
                        let st = Arc::clone(&state);
                        irori_core::task::spawn(async move {
                            if let Err(err) = st.fetch_segment(&ahead_url, true, false).await {
                                tracing::debug!("HLS lookahead fetch failed: {err:#}");
                            }
                        });
                    }
                    match state
                        .open_segment(&seg.url, seg.cacheable, seg.persist_lead)
                        .await
                    {
                        SegmentSource::Ready(payload) => {
                            write_payload_response(&mut write_half, "video/mp4", &payload, close)
                                .await?;
                        }
                        SegmentSource::Stream(reader) => {
                            stream_segment_response(&mut write_half, reader, close).await?;
                        }
                    }
                }
                None => {
                    write_response(&mut write_half, "404 Not Found", "text/plain", b"", close)
                        .await?;
                }
            }
        } else {
            write_response(&mut write_half, "404 Not Found", "text/plain", b"", close).await?;
        }

        if close {
            return Ok(());
        }
    }
}
