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

use anyhow::{Result, bail};
use parking_lot::Mutex;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::disk_cache;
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
    data: Arc<[u8]>,
    last_used: u64,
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

    pub(crate) fn get(&mut self, url: &str) -> Option<Arc<[u8]>> {
        let entry = self.entries.get_mut(url)?;
        self.tick = self.tick.wrapping_add(1);
        entry.last_used = self.tick;
        Some(Arc::clone(&entry.data))
    }

    pub(crate) fn insert(&mut self, url: String, data: Arc<[u8]>) {
        self.insert_with_budget(url, data, MAX_SEGMENT_CACHE_BYTES);
    }

    pub(crate) fn insert_with_budget(&mut self, url: String, data: Arc<[u8]>, budget: usize) {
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
}

type InFlightRx = watch::Receiver<Option<std::result::Result<Arc<[u8]>, String>>>;

pub(crate) struct ProxyState {
    pub(crate) token: String,
    next_playlist_id: AtomicU64,
    next_segment_id: AtomicU64,
    playlists: Mutex<HashMap<u64, String>>,
    playlist_order: Mutex<VecDeque<u64>>,
    segments: Mutex<HashMap<u64, SegmentEntry>>,
    segment_order: Mutex<VecDeque<u64>>,
    url_to_segment: Mutex<HashMap<String, u64>>,
    pub(crate) cache: Mutex<SegmentCache>,
    in_flight: Mutex<HashMap<String, InFlightRx>>,
}

pub(crate) struct LocalProxy {
    pub(crate) addr: SocketAddr,
    pub(crate) state: Arc<ProxyState>,
}

pub(crate) fn proxy_state() -> &'static Arc<ProxyState> {
    static STATE: OnceLock<Arc<ProxyState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Arc::new(ProxyState {
            token: uuid::Uuid::new_v4().simple().to_string(),
            next_playlist_id: AtomicU64::new(1),
            next_segment_id: AtomicU64::new(1),
            playlists: Mutex::new(HashMap::new()),
            playlist_order: Mutex::new(VecDeque::new()),
            segments: Mutex::new(HashMap::new()),
            segment_order: Mutex::new(VecDeque::new()),
            url_to_segment: Mutex::new(HashMap::new()),
            cache: Mutex::new(SegmentCache::new()),
            in_flight: Mutex::new(HashMap::new()),
        })
    })
}

pub(crate) async fn ensure_proxy() -> Result<&'static LocalProxy> {
    static PROXY: tokio::sync::OnceCell<LocalProxy> = tokio::sync::OnceCell::const_new();
    PROXY
        .get_or_try_init(|| async {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let addr = listener.local_addr()?;
            let state = Arc::clone(proxy_state());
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
        })
        .await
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
    fn register_segment(
        &self,
        url: &str,
        cacheable: bool,
        persist_lead: bool,
        next: Vec<String>,
    ) -> u64 {
        let mut by_url = self.url_to_segment.lock();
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

    pub(crate) async fn fetch_segment(
        &self,
        url: &str,
        cacheable: bool,
        persist_lead: bool,
    ) -> Result<Arc<[u8]>> {
        if let Some(hit) = self.cache.lock().get(url) {
            return Ok(hit);
        }
        if persist_lead && let Some(disk_hit) = disk_cache::read_lead(url).await {
            if cacheable {
                self.cache
                    .lock()
                    .insert(url.to_string(), Arc::clone(&disk_hit));
            }
            return Ok(disk_hit);
        }
        let existing = self.in_flight.lock().get(url).cloned();
        if let Some(mut rx) = existing {
            let res = rx
                .wait_for(|v| v.is_some())
                .await
                .ok()
                .and_then(|v| v.clone());
            return match res {
                Some(Ok(bytes)) => Ok(bytes),
                Some(Err(e)) => bail!("{e}"),
                None => bail!("in-flight segment cancelled"),
            };
        }

        let (tx, rx) = watch::channel(None);
        self.in_flight.lock().insert(url.to_string(), rx);

        let result: Result<Arc<[u8]>> = async {
            if !url.starts_with("https://") {
                bail!("segment must use HTTPS");
            }
            irori_core::net::ensure_online()?;
            let resp = http_client().get(url).send().await?.error_for_status()?;
            let bytes: Arc<[u8]> = resp.bytes().await?.to_vec().into();
            if cacheable {
                self.cache
                    .lock()
                    .insert(url.to_string(), Arc::clone(&bytes));
            }
            if persist_lead {
                disk_cache::spawn_write_lead(url.to_string(), Arc::clone(&bytes));
            }
            Ok(bytes)
        }
        .await;

        self.in_flight.lock().remove(url);
        let broadcast = match &result {
            Ok(b) => Ok(Arc::clone(b)),
            Err(e) => Err(format!("{e:#}")),
        };
        tx.send_modify(|slot| *slot = Some(broadcast));
        result
    }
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
                        .fetch_segment(&seg.url, seg.cacheable, seg.persist_lead)
                        .await
                    {
                        Ok(bytes) => {
                            write_response(&mut write_half, "200 OK", "video/mp4", &bytes, close)
                                .await?;
                        }
                        Err(_) => {
                            write_response(
                                &mut write_half,
                                "502 Bad Gateway",
                                "text/plain",
                                b"",
                                close,
                            )
                            .await?;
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
