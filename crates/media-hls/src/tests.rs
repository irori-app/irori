use std::sync::Arc;
use std::time::Duration;

use reqwest::Url;

use crate::disk_cache;
use crate::proxy::{SegmentCache, ensure_proxy};
use crate::{
    MIN_REMAINING_SEGMENTS, is_hls_url, parse_master, parse_media_playlist, select_variant,
    slice_offset,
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
    assert_eq!(
        v1080.uri,
        "https://cdn.example/trailers/1/hls_264_0_video.m3u8?t=99"
    );

    let v720 = select_variant(&variants, 1280).unwrap();
    assert_eq!(v720.width, Some(1280));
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
        let proxy = ensure_proxy().await.unwrap();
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
