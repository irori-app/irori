use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use reqwest::Url;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// Generous per-operation I/O timeout for loopback streaming tests under heavy
/// CI/Nix sandbox CPU contention (completes in milliseconds on the happy path).
const TEST_IO_TIMEOUT: Duration = Duration::from_secs(10);

use crate::disk_cache;
use crate::proxy::{SegmentCache, proxy_state, start_test_proxy};
use crate::{
    MIN_REMAINING_SEGMENTS, ResolvedHls, is_hls_url, parse_master, parse_media_playlist,
    playlist_cache, prepare_pair, select_variant, slice_offset,
};

const SAMPLE_MASTER: &str = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"main\",DEFAULT=YES,URI=\"hls_264_4_audio.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,AUDIO=\"aud\"
hls_264_0_video.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1280x720,AUDIO=\"aud\"
hls_264_1_video.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=1200000,RESOLUTION=854x480,AUDIO=\"aud\"
hls_264_2_video.m3u8
";

const SAMPLE_MEDIA: &str = "\
#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:3
#EXT-X-MAP:URI=\"dash_h264/init-stream0.m4s\"
#EXTINF:3.000,
dash_h264/chunk-stream0-00001.m4s
#EXTINF:3.000,
dash_h264/chunk-stream0-00002.m4s
#EXTINF:3.000,
dash_h264/chunk-stream0-00003.m4s
#EXTINF:3.000,
dash_h264/chunk-stream0-00004.m4s
#EXTINF:3.000,
dash_h264/chunk-stream0-00005.m4s
#EXT-X-ENDLIST
";

#[test]
fn selects_1080p_and_720p_variants_with_query_and_audio() {
    let base = Url::parse("https://cdn.example/trailers/1/hls_264_master.m3u8?t=99").unwrap();
    let (variants, audio) = parse_master(SAMPLE_MASTER, &base).unwrap();
    assert_eq!(variants.len(), 3);
    assert_eq!(
        audio.get("aud").map(String::as_str),
        Some("https://cdn.example/trailers/1/hls_264_4_audio.m3u8?t=99")
    );

    let v1080 = select_variant(&variants, 1920).unwrap();
    assert_eq!(v1080.width, Some(1920));
    assert_eq!(v1080.height, Some(1080));
    assert_eq!(v1080.source_size(), Some((1920, 1080)));
    assert_eq!(
        v1080.uri,
        "https://cdn.example/trailers/1/hls_264_0_video.m3u8?t=99"
    );

    let v720 = select_variant(&variants, 1280).unwrap();
    assert_eq!(v720.width, Some(1280));
    assert_eq!(v720.height, Some(720));
    assert_eq!(v720.source_size(), Some((1280, 720)));
    assert_eq!(
        v720.uri,
        "https://cdn.example/trailers/1/hls_264_1_video.m3u8?t=99"
    );
}

#[test]
fn slices_leading_segments_and_guards_short_clips() {
    let base = Url::parse("https://cdn.example/trailers/1/hls_264_0_video.m3u8").unwrap();
    let media = parse_media_playlist(SAMPLE_MEDIA, &base).unwrap();
    assert_eq!(
        media.map_uri.as_deref(),
        Some("https://cdn.example/trailers/1/dash_h264/init-stream0.m4s")
    );
    assert_eq!(media.segments.len(), 5);

    // 6s skips exactly two 3s segments with zero sub-segment seek needed.
    assert_eq!(
        slice_offset(&media, Duration::from_secs(6)),
        (2, Duration::ZERO)
    );
    assert_eq!(slice_offset(&media, Duration::ZERO), (0, Duration::ZERO));

    // Very large start still keeps MIN_REMAINING_SEGMENTS (2) playable.
    let (skip, _) = slice_offset(&media, Duration::from_secs(60));
    assert_eq!(skip, media.segments.len() - MIN_REMAINING_SEGMENTS);
}

#[test]
fn detects_only_https_m3u8_urls() {
    assert!(is_hls_url("https://cdn.example/master.m3u8?t=1"));
    assert!(is_hls_url("https://cdn.example/MASTER.M3U8"));
    assert!(!is_hls_url("http://cdn.example/master.m3u8"));
    assert!(!is_hls_url("https://cdn.example/movie.mp4"));
}

#[test]
fn loopback_proxy_enforces_token_and_serves_cached_segments() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let proxy = start_test_proxy().await.unwrap();
        let base = Url::parse("https://cdn.example/t/v.m3u8").unwrap();
        let media = parse_media_playlist(SAMPLE_MEDIA, &base).unwrap();
        proxy.state.cache.lock().insert(
            media.map_uri.clone().unwrap(),
            Arc::from(b"INITBYTES".as_slice()),
        );
        let pl = proxy.state.render_playlist(&media, 2);
        let pid = proxy.state.register_playlist(pl);

        let client = irori_core::http::client();
        // Wrong token rejected.
        let bad = client
            .get(format!("http://{}/wrong/p/{pid}.m3u8", proxy.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), 404);

        // Valid token serves sliced playlist starting at chunk-00003 with .m4s
        // segment extensions (required by FFmpeg's allowed_segment_extensions).
        let ok = client
            .get(format!(
                "http://{}/{}/p/{pid}.m3u8",
                proxy.addr, proxy.state.token
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), 200);
        let body = ok.text().await.unwrap();
        assert!(body.contains("#EXT-X-MAP:URI=\"/"));
        assert!(body.contains(".m4s\""));
        assert_eq!(body.matches("#EXTINF:").count(), 3);
        assert_eq!(body.matches(".m4s\n").count(), 3);

        // Cached init segment serves directly from RAM.
        let map_path = body
            .lines()
            .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
            .unwrap();
        assert!(map_path.ends_with(".m4s"));
        let seg = client
            .get(format!("http://{}{map_path}", proxy.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(seg.status(), 200);
        assert_eq!(seg.bytes().await.unwrap().as_ref(), b"INITBYTES");
    });
}

#[test]
fn ram_cache_evicts_least_recently_used_entry() {
    let mut cache = SegmentCache::new();
    cache.insert_with_budget("a".into(), Arc::from([1u8; 4].as_slice()), 8);
    cache.insert_with_budget("b".into(), Arc::from([2u8; 4].as_slice()), 8);
    // Touch "a" so "b" becomes the least recently used.
    assert!(cache.get("a").is_some());
    cache.insert_with_budget("c".into(), Arc::from([3u8; 4].as_slice()), 8);
    assert!(cache.get("a").is_some());
    assert!(cache.get("b").is_none());
    assert!(cache.get("c").is_some());
}

#[test]
fn disk_lead_cache_strips_query_and_enforces_budget() {
    assert_eq!(
        disk_cache::cache_key("https://cdn.example/a/chunk.m4s?t=1"),
        disk_cache::cache_key("https://cdn.example/a/chunk.m4s?t=999")
    );
    let dir = tempfile::tempdir().unwrap();
    disk_cache::write_lead_sync(
        dir.path(),
        "https://cdn.example/1.m4s",
        &[1u8; 10],
        15,
        false,
    )
    .unwrap();
    // Ensure distinct mtime order before writing second entry.
    std::thread::sleep(Duration::from_millis(15));
    disk_cache::write_lead_sync(
        dir.path(),
        "https://cdn.example/2.m4s",
        &[2u8; 10],
        15,
        true,
    )
    .unwrap();
    let segs: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("seg"))
        .collect();
    assert_eq!(segs.len(), 1);
    assert_eq!(std::fs::read(segs[0].path()).unwrap(), vec![2u8; 10]);
}

async fn spawn_gated_upstream(
    chunk1: Vec<u8>,
    chunk2: Vec<u8>,
    chunked_response: bool,
    gate_rx: watch::Receiver<bool>,
    requests: Arc<AtomicUsize>,
) -> std::net::SocketAddr {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let c1 = chunk1.clone();
            let c2 = chunk2.clone();
            let mut gate = gate_rx.clone();
            let reqs = Arc::clone(&requests);
            tokio::spawn(async move {
                reqs.fetch_add(1, Ordering::SeqCst);
                let (read_half, mut write_half) = stream.split();
                let mut reader = BufReader::new(read_half);
                let mut line = String::new();
                loop {
                    line.clear();
                    let n = reader.read_line(&mut line).await.unwrap_or(0);
                    if n == 0 || line == "\r\n" || line == "\n" {
                        break;
                    }
                }
                if chunked_response {
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    if write_half.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                    let c1_hdr = format!("{:x}\r\n", c1.len());
                    if write_half.write_all(c1_hdr.as_bytes()).await.is_err()
                        || write_half.write_all(&c1).await.is_err()
                        || write_half.write_all(b"\r\n").await.is_err()
                        || write_half.flush().await.is_err()
                    {
                        return;
                    }
                    if gate.wait_for(|&open| open).await.is_err() {
                        return;
                    }
                    let c2_hdr = format!("{:x}\r\n", c2.len());
                    if write_half.write_all(c2_hdr.as_bytes()).await.is_err()
                        || write_half.write_all(&c2).await.is_err()
                        || write_half.write_all(b"\r\n0\r\n\r\n").await.is_err()
                    {
                        return;
                    }
                } else {
                    let total = c1.len() + c2.len();
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    if write_half.write_all(header.as_bytes()).await.is_err()
                        || write_half.write_all(&c1).await.is_err()
                        || write_half.flush().await.is_err()
                    {
                        return;
                    }
                    if gate.wait_for(|&open| open).await.is_err() {
                        return;
                    }
                    if write_half.write_all(&c2).await.is_err() {
                        return;
                    }
                }
                if let Err(err) = write_half.flush().await {
                    tracing::debug!("test upstream flush failed: {err}");
                }
            });
        }
    });
    addr
}

async fn read_http_headers(reader: &mut BufReader<TcpStream>) -> (String, Vec<String>) {
    let mut status_line = String::new();
    reader.read_line(&mut status_line).await.unwrap();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.unwrap();
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        headers.push(line.trim_end().to_string());
    }
    (status_line.trim_end().to_string(), headers)
}

async fn read_chunked_until(reader: &mut BufReader<TcpStream>, target: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(target);
    while out.len() < target {
        let mut size_line = String::new();
        let n = reader.read_line(&mut size_line).await.unwrap();
        assert!(n > 0, "unexpected EOF while reading chunk size");
        let size = usize::from_str_radix(size_line.trim(), 16).unwrap();
        assert!(size > 0, "unexpected terminating chunk before target bytes");
        let mut buf = vec![0u8; size];
        reader.read_exact(&mut buf).await.unwrap();
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).await.unwrap();
        assert_eq!(&crlf, b"\r\n");
        out.extend_from_slice(&buf);
    }
    out
}

async fn read_chunked_eof(reader: &mut BufReader<TcpStream>) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        let n = reader.read_line(&mut size_line).await.unwrap();
        assert!(n > 0, "unexpected EOF waiting for chunk terminator");
        let size = usize::from_str_radix(size_line.trim(), 16).unwrap();
        if size == 0 {
            let mut crlf = [0u8; 2];
            reader.read_exact(&mut crlf).await.unwrap();
            assert_eq!(&crlf, b"\r\n");
            break;
        }
        let mut buf = vec![0u8; size];
        reader.read_exact(&mut buf).await.unwrap();
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).await.unwrap();
        assert_eq!(&crlf, b"\r\n");
        out.extend_from_slice(&buf);
    }
    out
}

#[test]
fn progressive_delivery_streams_first_chunk_before_upstream_completes() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let chunk1 = vec![0xAAu8; 64 * 1024];
        let chunk2 = vec![0xBBu8; 64 * 1024];
        let (gate_tx, gate_rx) = watch::channel(false);
        let reqs = Arc::new(AtomicUsize::new(0));
        let upstream = spawn_gated_upstream(
            chunk1.clone(),
            chunk2.clone(),
            false,
            gate_rx,
            Arc::clone(&reqs),
        )
        .await;

        let proxy = start_test_proxy().await.unwrap();
        let upstream_url = format!("http://{upstream}/chunk-00003.m4s");
        let sid = proxy
            .state
            .register_segment(&upstream_url, true, false, Vec::new());

        let mut stream = TcpStream::connect(proxy.addr).await.unwrap();
        let req = format!(
            "GET /{}/s/{sid}.m4s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            proxy.state.token
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut reader = BufReader::new(stream);

        let (status, headers) =
            tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut reader))
                .await
                .expect("headers should arrive before upstream finishes");
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(
            headers
                .iter()
                .any(|h| h.eq_ignore_ascii_case("content-length: 131072")),
            "expected Content-Length header, got {headers:?}"
        );

        // Must receive chunk 1 BEFORE releasing the upstream gate.
        let mut got1 = vec![0u8; chunk1.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, reader.read_exact(&mut got1))
            .await
            .expect("first chunk must arrive progressively before upstream completes")
            .unwrap();
        assert_eq!(got1, chunk1);
        assert!(
            proxy.state.cache.lock().get(&upstream_url).is_none(),
            "incomplete stream must not be committed to RAM LRU yet"
        );

        // Release upstream to send chunk 2 and finish.
        let _ = gate_tx.send(true);
        let mut got2 = vec![0u8; chunk2.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, reader.read_exact(&mut got2))
            .await
            .expect("second chunk should arrive after gate opens")
            .unwrap();
        assert_eq!(got2, chunk2);

        let mut eof_buf = [0u8; 1];
        assert_eq!(
            tokio::time::timeout(TEST_IO_TIMEOUT, reader.read(&mut eof_buf))
                .await
                .expect("proxy should close connection after segment finishes")
                .unwrap(),
            0
        );

        let cached = proxy
            .state
            .cache
            .lock()
            .get(&upstream_url)
            .expect("completed segment must land in RAM LRU");
        let mut expected = chunk1;
        expected.extend_from_slice(&chunk2);
        assert_eq!(cached.as_ref(), expected.as_slice());
        assert_eq!(reqs.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn progressive_delivery_uses_chunked_encoding_when_content_length_absent() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let chunk1 = vec![0x11u8; 32 * 1024];
        let chunk2 = vec![0x22u8; 32 * 1024];
        let (gate_tx, gate_rx) = watch::channel(false);
        let reqs = Arc::new(AtomicUsize::new(0));
        let upstream = spawn_gated_upstream(
            chunk1.clone(),
            chunk2.clone(),
            true,
            gate_rx,
            Arc::clone(&reqs),
        )
        .await;

        let proxy = start_test_proxy().await.unwrap();
        let upstream_url = format!("http://{upstream}/chunked.m4s");
        let sid = proxy
            .state
            .register_segment(&upstream_url, true, false, Vec::new());

        let mut stream = TcpStream::connect(proxy.addr).await.unwrap();
        let req = format!(
            "GET /{}/s/{sid}.m4s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            proxy.state.token
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut reader = BufReader::new(stream);

        let (status, headers) =
            tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut reader))
                .await
                .expect("chunked headers should arrive before upstream finishes");
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(
            headers
                .iter()
                .any(|h| h.eq_ignore_ascii_case("transfer-encoding: chunked")),
            "expected Transfer-Encoding: chunked, got {headers:?}"
        );

        let got1 = tokio::time::timeout(
            TEST_IO_TIMEOUT,
            read_chunked_until(&mut reader, chunk1.len()),
        )
        .await
        .expect("first chunked payload must arrive before gate opens");
        assert_eq!(got1, chunk1);

        let _ = gate_tx.send(true);
        let got2 = tokio::time::timeout(TEST_IO_TIMEOUT, read_chunked_eof(&mut reader))
            .await
            .expect("second chunked payload and terminator should arrive");
        assert_eq!(got2, chunk2);

        let cached = proxy
            .state
            .cache
            .lock()
            .get(&upstream_url)
            .expect("completed chunked segment must land in RAM LRU");
        let mut expected = chunk1;
        expected.extend_from_slice(&chunk2);
        assert_eq!(cached.as_ref(), expected.as_slice());
        assert_eq!(reqs.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn concurrent_readers_share_inflight_stream_without_duplicating_upstream() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let chunk1 = vec![0x33u8; 48 * 1024];
        let chunk2 = vec![0x44u8; 48 * 1024];
        let (gate_tx, gate_rx) = watch::channel(false);
        let reqs = Arc::new(AtomicUsize::new(0));
        let upstream = spawn_gated_upstream(
            chunk1.clone(),
            chunk2.clone(),
            false,
            gate_rx,
            Arc::clone(&reqs),
        )
        .await;

        let proxy = start_test_proxy().await.unwrap();
        let upstream_url = format!("http://{upstream}/shared.m4s");
        let sid = proxy
            .state
            .register_segment(&upstream_url, true, false, Vec::new());
        let req = format!(
            "GET /{}/s/{sid}.m4s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            proxy.state.token
        );

        // Client A opens first and receives chunk 1 while upstream is gated.
        let mut s_a = TcpStream::connect(proxy.addr).await.unwrap();
        s_a.write_all(req.as_bytes()).await.unwrap();
        let mut r_a = BufReader::new(s_a);
        let (st_a, _) = tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut r_a))
            .await
            .unwrap();
        assert_eq!(st_a, "HTTP/1.1 200 OK");
        let mut a1 = vec![0u8; chunk1.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, r_a.read_exact(&mut a1))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a1, chunk1);

        // Client B joins mid-stream while upstream is still paused at the gate.
        let mut s_b = TcpStream::connect(proxy.addr).await.unwrap();
        s_b.write_all(req.as_bytes()).await.unwrap();
        let mut r_b = BufReader::new(s_b);
        let (st_b, _) = tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut r_b))
            .await
            .unwrap();
        assert_eq!(st_b, "HTTP/1.1 200 OK");
        let mut b1 = vec![0u8; chunk1.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read_exact(&mut b1))
            .await
            .expect("second concurrent reader must also receive chunk 1 progressively")
            .unwrap();
        assert_eq!(b1, chunk1);

        // Release upstream; both clients finish identically with only 1 upstream request.
        let _ = gate_tx.send(true);
        let mut a2 = vec![0u8; chunk2.len()];
        let mut b2 = vec![0u8; chunk2.len()];
        let (res_a, res_b) = tokio::join!(
            tokio::time::timeout(TEST_IO_TIMEOUT, r_a.read_exact(&mut a2)),
            tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read_exact(&mut b2)),
        );
        res_a.unwrap().unwrap();
        res_b.unwrap().unwrap();
        assert_eq!(a2, chunk2);
        assert_eq!(b2, chunk2);

        // Wait for the proxy to close both `Connection: close` responses, which
        // happens strictly after the producer observes upstream EOF and commits
        // the segment to the RAM LRU cache.
        let mut eof_a = [0u8; 1];
        let mut eof_b = [0u8; 1];
        let (close_a, close_b) = tokio::join!(
            tokio::time::timeout(TEST_IO_TIMEOUT, r_a.read(&mut eof_a)),
            tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read(&mut eof_b)),
        );
        assert_eq!(close_a.unwrap().unwrap(), 0);
        assert_eq!(close_b.unwrap().unwrap(), 0);

        assert_eq!(
            reqs.load(Ordering::SeqCst),
            1,
            "concurrent readers must deduplicate into one upstream request"
        );
        let cached = proxy
            .state
            .cache
            .lock()
            .get(&upstream_url)
            .expect("shared segment must be cached in RAM LRU on completion");
        let mut expected = chunk1;
        expected.extend_from_slice(&chunk2);
        assert_eq!(cached.as_ref(), expected.as_slice());
    });
}

#[test]
fn client_disconnect_does_not_abort_shared_download() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let chunk1 = vec![0x55u8; 32 * 1024];
        let chunk2 = vec![0x66u8; 32 * 1024];
        let (gate_tx, gate_rx) = watch::channel(false);
        let reqs = Arc::new(AtomicUsize::new(0));
        let upstream = spawn_gated_upstream(
            chunk1.clone(),
            chunk2.clone(),
            false,
            gate_rx,
            Arc::clone(&reqs),
        )
        .await;

        let proxy = start_test_proxy().await.unwrap();
        let upstream_url = format!("http://{upstream}/disconnect.m4s");
        let sid = proxy
            .state
            .register_segment(&upstream_url, true, false, Vec::new());
        let req = format!(
            "GET /{}/s/{sid}.m4s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            proxy.state.token
        );

        let mut s_a = TcpStream::connect(proxy.addr).await.unwrap();
        s_a.write_all(req.as_bytes()).await.unwrap();
        let mut r_a = BufReader::new(s_a);
        let (st_a, _) = tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut r_a))
            .await
            .unwrap();
        assert_eq!(st_a, "HTTP/1.1 200 OK");
        let mut a1 = vec![0u8; chunk1.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, r_a.read_exact(&mut a1))
            .await
            .unwrap()
            .unwrap();

        let mut s_b = TcpStream::connect(proxy.addr).await.unwrap();
        s_b.write_all(req.as_bytes()).await.unwrap();
        let mut r_b = BufReader::new(s_b);
        let (st_b, _) = tokio::time::timeout(TEST_IO_TIMEOUT, read_http_headers(&mut r_b))
            .await
            .unwrap();
        assert_eq!(st_b, "HTTP/1.1 200 OK");
        let mut b1 = vec![0u8; chunk1.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read_exact(&mut b1))
            .await
            .unwrap()
            .unwrap();

        // Client A disconnects mid-stream; Client B must still complete cleanly.
        drop(r_a);
        let _ = gate_tx.send(true);

        let mut b2 = vec![0u8; chunk2.len()];
        tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read_exact(&mut b2))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(b2, chunk2);

        // Wait for EOF so the producer has observed upstream completion and
        // committed the segment to the RAM LRU cache before inspecting it.
        let mut eof_b = [0u8; 1];
        assert_eq!(
            tokio::time::timeout(TEST_IO_TIMEOUT, r_b.read(&mut eof_b))
                .await
                .unwrap()
                .unwrap(),
            0
        );
        assert_eq!(reqs.load(Ordering::SeqCst), 1);

        let cached = proxy.state.cache.lock().get(&upstream_url).unwrap();
        let mut expected = chunk1;
        expected.extend_from_slice(&chunk2);
        assert_eq!(cached.as_ref(), expected.as_slice());
    });
}

#[test]
fn prepared_hls_populates_source_size_for_1080p_and_720p() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let master_url = "https://cdn.example/source-size-test/hls_264_master.m3u8";
        let master_base = Url::parse(master_url).unwrap();
        let (variants, audio_groups) = parse_master(SAMPLE_MASTER, &master_base).unwrap();
        let audio_base = Url::parse(audio_groups.get("aud").unwrap()).unwrap();
        let audio_pl = parse_media_playlist(SAMPLE_MEDIA, &audio_base).unwrap();

        for &(bucket, expected_size) in
            &[(1920u32, (1920u32, 1080u32)), (1280u32, (1280u32, 720u32))]
        {
            let chosen = select_variant(&variants, bucket).unwrap();
            assert_eq!(chosen.source_size(), Some(expected_size));
            let v_base = Url::parse(&chosen.uri).unwrap();
            let v_pl = parse_media_playlist(SAMPLE_MEDIA, &v_base).unwrap();

            // Seed lead segments in RAM so prepare_pair warmup finishes offline.
            {
                let mut cache = proxy_state().cache.lock();
                if let Some(map) = &v_pl.map_uri {
                    cache.insert(map.clone(), Arc::from(b"VINIT".as_slice()));
                }
                if let Some(seg) = v_pl.segments.get(2) {
                    cache.insert(seg.uri.clone(), Arc::from(b"VSEG3".as_slice()));
                }
                if let Some(map) = &audio_pl.map_uri {
                    cache.insert(map.clone(), Arc::from(b"AINIT".as_slice()));
                }
                if let Some(seg) = audio_pl.segments.get(2) {
                    cache.insert(seg.uri.clone(), Arc::from(b"ASEG3".as_slice()));
                }
            }

            playlist_cache().lock().insert(
                (master_url.to_string(), bucket),
                Arc::new(ResolvedHls {
                    video: v_pl,
                    audio: Some(audio_pl.clone()),
                    source_size: chosen.source_size(),
                }),
            );
        }

        let p1080 = prepare_pair(master_url, None, 1920, Duration::from_secs(6), true)
            .await
            .unwrap();
        assert_eq!(p1080.source_size, Some((1920, 1080)));
        assert!(p1080.audio_url.is_some());
        assert_eq!(p1080.rem_start, Duration::ZERO);

        let p720 = prepare_pair(master_url, None, 1280, Duration::from_secs(6), false)
            .await
            .unwrap();
        assert_eq!(p720.source_size, Some((1280, 720)));
        assert!(p720.audio_url.is_none());
        assert_eq!(p720.rem_start, Duration::ZERO);
    });
}

#[test]
fn upstream_error_before_headers_returns_502_without_caching() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let (r, mut w) = stream.split();
                let mut reader = BufReader::new(r);
                let mut line = String::new();
                loop {
                    line.clear();
                    let n = reader.read_line(&mut line).await.unwrap_or(0);
                    if n == 0 || line == "\r\n" || line == "\n" {
                        break;
                    }
                }
                let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                if let Err(err) = w.write_all(resp.as_bytes()).await {
                    tracing::debug!("test 500 write failed: {err}");
                }
            }
        });

        let proxy = start_test_proxy().await.unwrap();
        let upstream_url = format!("http://{upstream}/broken.m4s");
        let sid = proxy
            .state
            .register_segment(&upstream_url, true, false, Vec::new());

        let mut stream = TcpStream::connect(proxy.addr).await.unwrap();
        let req = format!(
            "GET /{}/s/{sid}.m4s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            proxy.state.token
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut reader = BufReader::new(stream);
        let (status, _) = read_http_headers(&mut reader).await;
        assert_eq!(status, "HTTP/1.1 502 Bad Gateway");
        assert!(proxy.state.cache.lock().get(&upstream_url).is_none());
    });
}
