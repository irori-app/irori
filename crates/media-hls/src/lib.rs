//! Low-latency HLS resolver, playlist slicer, and authenticated loopback
//! segment proxy for remote store trailers and paired HLS streams.
//!
//! Steam's `hls_264_master.m3u8` exposes 5 variants (1080p, 720p, 480p, 360p,
//! audio). Passing the master playlist to `ffmpeg` with `-ss 6` forces its HLS
//! demuxer to probe all variants and perform redundant HTTP downloads on seek
//! (~6.7 s to frame 1). This crate instead:
//! 1. Resolves the master playlist once over a warm HTTP/2 `reqwest::Client`,
//!    selecting the highest variant up to the stage's physical width (up to
//!    1080p) plus its matching audio playlist in parallel.
//! 2. Slices leading segments for `start > 0` in the generated playlist so
//!    `ffmpeg` starts directly at the target segment with no `-ss` seek.
//! 3. Serves rewritten playlists and segments over a session-authenticated
//!    `127.0.0.1` loopback HTTP/1.1 proxy backed by a 48 MB RAM LRU cache and
//!    a 64 MB disk lead cache, with event-driven in-flight deduplication.

#![forbid(unsafe_code)]

mod disk_cache;
mod proxy;
mod stream;
#[cfg(test)]
mod tests;
pub mod ytdlp;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use parking_lot::Mutex;
use reqwest::Url;

use proxy::{ensure_proxy, proxy_state, try_proxy_state};

const MAX_PLAYLIST_CACHE: usize = 128;
/// Always retain at least two segments so short trailers never become empty.
const MIN_REMAINING_SEGMENTS: usize = 2;
/// Retain recently fetched playback segments during volatile cache sweeps so
/// active `ffmpeg` seeks or retries never stall.
const RECENT_SEGMENT_KEEP: Duration = Duration::from_secs(15);

/// Rewritten loopback playlist URLs ready for `ffmpeg`.
#[derive(Debug, Clone)]
pub struct PreparedHls {
    pub video_url: String,
    pub audio_url: Option<String>,
    /// Sub-segment seek remainder after dropping whole leading segments
    /// (typically zero for Steam's 3 s segments at a 6 s skip).
    pub rem_start: Duration,
    /// Selected video variant's native `(width, height)` from `RESOLUTION=WxH`
    /// in the master playlist, when declared.
    pub source_size: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
pub(crate) struct MediaPlaylist {
    pub(crate) target_duration: u32,
    pub(crate) map_uri: Option<String>,
    pub(crate) segments: Vec<MediaSegment>,
}

#[derive(Debug, Clone)]
pub(crate) struct MediaSegment {
    pub(crate) duration: f64,
    pub(crate) uri: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedHls {
    pub(crate) video: MediaPlaylist,
    pub(crate) audio: Option<MediaPlaylist>,
    pub(crate) source_size: Option<(u32, u32)>,
}

/// Whether `url` is an HTTPS HLS playlist (`.m3u8`).
pub fn is_hls_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("m3u8"))
}

pub(crate) fn http_client() -> reqwest::Client {
    irori_core_io::http::client()
}

type PlaylistCache = Mutex<HashMap<(String, u32), Arc<ResolvedHls>>>;

static PLAYLIST_CACHE: OnceLock<PlaylistCache> = OnceLock::new();

pub(crate) fn playlist_cache() -> &'static PlaylistCache {
    PLAYLIST_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Release discardable HLS RAM caches (stale segment buffers, resolved
/// playlists, and cached `yt-dlp` stream URLs) while preserving any active
/// `in_flight` streams and recently accessed playback segments so active
/// playback, seeks, and retries never stall. Does not initialize global proxy
/// state if HLS playback has never been used.
pub fn clear_volatile_caches() {
    clear_volatile_caches_at(Instant::now(), RECENT_SEGMENT_KEEP);
}

pub(crate) fn clear_volatile_caches_at(now: Instant, keep_recent: Duration) {
    let fully_idle = match try_proxy_state() {
        Some(state) => state.clear_volatile_at(now, keep_recent),
        None => true,
    };
    if fully_idle {
        if let Some(cache) = PLAYLIST_CACHE.get() {
            let mut guard = cache.lock();
            if !guard.is_empty() {
                guard.clear();
                guard.shrink_to_fit();
            }
        }
        ytdlp::clear_cache();
    }
}

async fn fetch_text(url: &str) -> Result<String> {
    if !url.starts_with("https://") {
        bail!("HLS playlist must use HTTPS");
    }
    irori_core_io::net::ensure_online()?;
    let resp = http_client().get(url).send().await?.error_for_status()?;
    Ok(resp.text().await?)
}

fn resolve_uri(base: &Url, rel: &str) -> Option<String> {
    let mut joined = base.join(rel.trim()).ok()?;
    if joined.scheme() != "https" {
        return None;
    }
    if joined.query().is_none()
        && let Some(q) = base.query()
    {
        joined.set_query(Some(q));
    }
    Some(joined.into())
}

fn attr_value<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=");
    let (_, rest) = attrs.split_once(&needle)?;
    if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split_once('"').map(|(v, _)| v)
    } else {
        Some(rest.split(',').next().unwrap_or(rest).trim())
    }
}

fn parse_resolution(raw: &str) -> Option<(u32, u32)> {
    let (w, h) = raw.split_once(['x', 'X'])?;
    let w = w.parse().ok()?;
    let h = h.parse().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

#[derive(Debug, Clone)]
pub(crate) struct VariantSpec {
    pub(crate) uri: String,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) bandwidth: u64,
    pub(crate) audio_group: Option<String>,
}

impl VariantSpec {
    pub(crate) fn source_size(&self) -> Option<(u32, u32)> {
        self.width.zip(self.height)
    }
}

struct PendingVariant {
    width: Option<u32>,
    height: Option<u32>,
    bandwidth: u64,
    audio_group: Option<String>,
}

pub(crate) fn parse_master(
    text: &str,
    base: &Url,
) -> Option<(Vec<VariantSpec>, HashMap<String, String>)> {
    let mut audio_groups: HashMap<String, String> = HashMap::new();
    let mut variants: Vec<VariantSpec> = Vec::new();
    let mut pending: Option<PendingVariant> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MEDIA:") {
            if attr_value(attrs, "TYPE") == Some("AUDIO")
                && let (Some(group), Some(uri)) =
                    (attr_value(attrs, "GROUP-ID"), attr_value(attrs, "URI"))
                && let Some(abs) = resolve_uri(base, uri)
            {
                let is_default = attr_value(attrs, "DEFAULT") == Some("YES");
                if is_default || !audio_groups.contains_key(group) {
                    audio_groups.insert(group.to_string(), abs);
                }
            }
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let resolution = attr_value(attrs, "RESOLUTION").and_then(parse_resolution);
            let width = resolution.map(|(w, _)| w);
            let height = resolution.map(|(_, h)| h);
            let bandwidth = attr_value(attrs, "BANDWIDTH")
                .and_then(|b| b.parse().ok())
                .unwrap_or(0);
            let audio_group = attr_value(attrs, "AUDIO").map(str::to_string);
            pending = Some(PendingVariant {
                width,
                height,
                bandwidth,
                audio_group,
            });
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(spec) = pending.take()
            && let Some(uri) = resolve_uri(base, line)
        {
            variants.push(VariantSpec {
                uri,
                width: spec.width,
                height: spec.height,
                bandwidth: spec.bandwidth,
                audio_group: spec.audio_group,
            });
        }
    }
    if variants.is_empty() {
        None
    } else {
        Some((variants, audio_groups))
    }
}

pub(crate) fn select_variant(variants: &[VariantSpec], max_width: u32) -> Option<&VariantSpec> {
    let fitting = variants
        .iter()
        .filter(|v| v.width.is_some_and(|w| w <= max_width))
        .max_by_key(|v| (v.width.unwrap_or(0), v.bandwidth));
    if fitting.is_some() {
        return fitting;
    }
    let smallest_over = variants
        .iter()
        .filter(|v| v.width.is_some())
        .min_by_key(|v| (v.width.unwrap_or(u32::MAX), v.bandwidth));
    smallest_over.or_else(|| variants.iter().max_by_key(|v| v.bandwidth))
}

pub(crate) fn parse_media_playlist(text: &str, base: &Url) -> Option<MediaPlaylist> {
    let mut target_duration = 4u32;
    let mut map_uri: Option<String> = None;
    let mut segments: Vec<MediaSegment> = Vec::new();
    let mut pending_dur: Option<f64> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(val) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            if let Ok(d) = val.trim().parse::<u32>() {
                target_duration = d.max(1);
            }
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = attr_value(attrs, "URI") {
                map_uri = resolve_uri(base, uri);
            }
            continue;
        }
        if let Some(val) = line.strip_prefix("#EXTINF:") {
            let num = val.split(',').next().unwrap_or("").trim();
            pending_dur = num.parse::<f64>().ok().filter(|d| *d > 0.0);
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(duration) = pending_dur.take()
            && let Some(uri) = resolve_uri(base, line)
        {
            segments.push(MediaSegment { duration, uri });
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(MediaPlaylist {
            target_duration,
            map_uri,
            segments,
        })
    }
}

/// Bucket decode width to avoid redundant playlist resolutions for slightly
/// different window sizes while preserving crisp 1080p vs 720p selection.
fn width_bucket(width: u32) -> u32 {
    if width >= 1440 { 1920 } else { 1280 }
}

async fn resolve_hls(master_url: &str, max_width: u32) -> Result<Arc<ResolvedHls>> {
    let bucket = width_bucket(max_width);
    let key = (master_url.to_string(), bucket);
    if let Some(hit) = playlist_cache().lock().get(&key).cloned() {
        return Ok(hit);
    }

    let base = Url::parse(master_url).context("invalid HLS URL")?;
    let text = fetch_text(master_url).await?;
    let resolved = if let Some((variants, audio_groups)) = parse_master(&text, &base) {
        let chosen = select_variant(&variants, bucket).context("no HLS video variant")?;
        let audio_url = chosen
            .audio_group
            .as_deref()
            .and_then(|g| audio_groups.get(g))
            .or_else(|| audio_groups.values().next())
            .cloned();

        let (v_res, a_res) = match audio_url {
            Some(ref a_url) => {
                let (v, a) = tokio::join!(fetch_text(&chosen.uri), fetch_text(a_url));
                (v, Some((a_url.as_str(), a)))
            }
            None => (fetch_text(&chosen.uri).await, None),
        };
        let v_text = v_res?;
        let v_base = Url::parse(&chosen.uri)?;
        let video = parse_media_playlist(&v_text, &v_base).context("empty HLS video playlist")?;
        let audio = match a_res {
            Some((a_url, Ok(a_text))) => Url::parse(a_url)
                .ok()
                .and_then(|u| parse_media_playlist(&a_text, &u)),
            _ => None,
        };
        Arc::new(ResolvedHls {
            video,
            audio,
            source_size: chosen.source_size(),
        })
    } else {
        let video = parse_media_playlist(&text, &base).context("not a valid HLS playlist")?;
        Arc::new(ResolvedHls {
            video,
            audio: None,
            source_size: None,
        })
    };

    let mut guard = playlist_cache().lock();
    if guard.len() >= MAX_PLAYLIST_CACHE {
        guard.clear();
    }
    guard.insert(key, Arc::clone(&resolved));
    Ok(resolved)
}

/// Compute `(skip_count, remaining_seek)` for `media` starting at `start`.
pub(crate) fn slice_offset(media: &MediaPlaylist, start: Duration) -> (usize, Duration) {
    if start.is_zero() || media.segments.len() <= MIN_REMAINING_SEGMENTS {
        return (0, Duration::ZERO);
    }
    let target = start.as_secs_f64();
    let max_skip = media.segments.len() - MIN_REMAINING_SEGMENTS;
    let mut skip = 0usize;
    let mut elapsed = 0.0f64;
    for seg in media.segments.iter().take(max_skip) {
        if elapsed + seg.duration <= target + 0.05 {
            elapsed += seg.duration;
            skip += 1;
        } else {
            break;
        }
    }
    if skip == 0 {
        let total: f64 = media.segments.iter().map(|s| s.duration).sum();
        if total <= target + 0.5 {
            return (0, Duration::ZERO);
        }
        return (0, start);
    }
    let rem = (target - elapsed).max(0.0);
    // Avoid spawning an ffmpeg seek for negligible sub-segment drift.
    let rem_start = if rem < 0.25 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(rem)
    };
    (skip, rem_start)
}

fn lead_urls(media: &MediaPlaylist, skip: usize) -> Vec<String> {
    let mut urls = Vec::with_capacity(2);
    if let Some(map) = &media.map_uri {
        urls.push(map.clone());
    }
    if let Some(seg) = media.segments.get(skip) {
        urls.push(seg.uri.clone());
    }
    urls
}

/// Lightweight neighbor prefetch: resolves `master.m3u8` and variant playlists
/// (~20 KB text) into RAM without downloading any video segments.
pub async fn prefetch_playlists(url: &str, max_width: u32) {
    if !is_hls_url(url) || irori_core_io::net::working_offline() {
        return;
    }
    if let Err(e) = resolve_hls(url, max_width).await {
        tracing::debug!("HLS playlist prefetch failed: {e:#}");
    }
}

/// Download `init` + first playable segment (video, plus audio when requested)
/// in parallel into the bounded RAM cache so `ffmpeg` starts with zero network
/// wait at reveal time.
pub async fn warm_preview(url: &str, max_width: u32, start: Duration, with_audio: bool) {
    if !is_hls_url(url) || irori_core_io::net::working_offline() {
        return;
    }
    let Ok(resolved) = resolve_hls(url, max_width).await else {
        return;
    };
    let (v_skip, _) = slice_offset(&resolved.video, start);
    let mut urls = lead_urls(&resolved.video, v_skip);
    if with_audio && let Some(audio) = &resolved.audio {
        let (a_skip, _) = slice_offset(audio, start);
        urls.extend(lead_urls(audio, a_skip));
    }
    let state = Arc::clone(proxy_state());
    let futs = urls.into_iter().map(|u| {
        let st = Arc::clone(&state);
        async move {
            if let Err(err) = st.fetch_segment(&u, true, true).await {
                tracing::debug!("HLS preview warmup failed: {err:#}");
            }
        }
    });
    futures::future::join_all(futs).await;
}

/// Resolve an HTTPS HLS video stream (and optional separate HTTPS HLS audio
/// stream, such as YouTube `yt-dlp` streams in Press/News) into sliced loopback
/// proxy playlists ready for `ffmpeg`.
pub async fn prepare_pair(
    url: &str,
    separate_audio_url: Option<&str>,
    max_width: u32,
    start: Duration,
    with_audio: bool,
) -> Option<PreparedHls> {
    if !is_hls_url(url) || irori_core_io::net::working_offline() {
        return None;
    }
    if let Some(a_url) = separate_audio_url
        && !is_hls_url(a_url)
    {
        return None;
    }

    let (video_pl, audio_pl, source_size) = match separate_audio_url {
        Some(a_url) if with_audio => {
            let (v_res, a_res) = tokio::join!(resolve_hls(url, max_width), resolve_hls(a_url, 320));
            let (v, size) = match v_res {
                Ok(r) => (r.video.clone(), r.source_size),
                Err(e) => {
                    tracing::debug!("HLS video prepare falling back to direct URL: {e:#}");
                    return None;
                }
            };
            let a = a_res.ok().map(|r| r.video.clone());
            (v, a, size)
        }
        _ => {
            let resolved = match resolve_hls(url, max_width).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!("HLS prepare falling back to direct URL: {e:#}");
                    return None;
                }
            };
            (
                resolved.video.clone(),
                resolved.audio.clone(),
                resolved.source_size,
            )
        }
    };

    let proxy = match ensure_proxy().await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("HLS loopback proxy unavailable: {e:#}");
            return None;
        }
    };

    let (v_skip, rem_start) = slice_offset(&video_pl, start);
    let v_body = proxy.state.render_playlist(&video_pl, v_skip);
    let v_pid = proxy.state.register_playlist(v_body);
    let video_url = format!("http://{}/{}/p/{v_pid}.m3u8", proxy.addr, proxy.state.token);

    let (audio_url, a_skip) = if with_audio && let Some(audio) = &audio_pl {
        let (a_skip, _) = slice_offset(audio, start);
        let a_body = proxy.state.render_playlist(audio, a_skip);
        let a_pid = proxy.state.register_playlist(a_body);
        (
            Some(format!(
                "http://{}/{}/p/{a_pid}.m3u8",
                proxy.addr, proxy.state.token
            )),
            Some(a_skip),
        )
    } else {
        (None, None)
    };

    // Kick off parallel background warmup so ffmpeg never stalls on serial
    // RTTs: prioritize small init segments and the first audio segment ahead of
    // the larger first video segment (which ffmpeg streams progressively from
    // the shared in-flight `StreamingSegment`).
    let mut warmup = Vec::with_capacity(4);
    if let Some(v_map) = &video_pl.map_uri {
        warmup.push(v_map.clone());
    }
    if let (Some(audio), Some(sk)) = (&audio_pl, a_skip) {
        warmup.extend(lead_urls(audio, sk));
    }
    if let Some(v_lead) = video_pl.segments.get(v_skip) {
        warmup.push(v_lead.uri.clone());
    }
    let state = Arc::clone(&proxy.state);
    for seg_url in warmup {
        let st = Arc::clone(&state);
        irori_core::task::spawn(async move {
            if let Err(err) = st.fetch_segment(&seg_url, true, true).await {
                tracing::debug!("HLS prepare warmup failed: {err:#}");
            }
        });
    }

    Some(PreparedHls {
        video_url,
        audio_url,
        rem_start,
        source_size,
    })
}
