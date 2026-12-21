use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use irori_depot::test_server::{Resp, TestServer, serve_bytes};
use serde_json::json;

use crate::tls::{CertRejection, RommCertVerifier, extract_cert_rejection};
use crate::{
    Client, ClientConfig, DEFAULT_PAGE_LIMIT, DownloadOutcome, MAX_COVER_BYTES, PageResponse,
    Platform, Rom, RomFile, RommError, TlsMode, UrlScope, cert_fingerprint, normalize_fingerprint,
    validate_server_url,
};

fn test_client(base: &str, token: &str) -> Client {
    let url = validate_server_url(base, false).expect("valid local test server URL");
    Client::new(ClientConfig::new(url, token)).expect("build test client")
}

#[test]
fn url_validation_classifies_loopback_lan_and_remote_hosts() {
    let cases = [
        (
            "http://localhost:8080/",
            "http://localhost:8080",
            UrlScope::Loopback,
        ),
        (
            "http://romm.localhost:8080",
            "http://romm.localhost:8080",
            UrlScope::Loopback,
        ),
        (
            "http://127.0.0.1:8080///",
            "http://127.0.0.1:8080",
            UrlScope::Loopback,
        ),
        (
            "http://127.42.1.9:3000",
            "http://127.42.1.9:3000",
            UrlScope::Loopback,
        ),
        (
            "http://[::1]:8080/",
            "http://[::1]:8080",
            UrlScope::Loopback,
        ),
        (
            "http://[::ffff:127.0.0.1]:8080",
            "http://[::ffff:7f00:1]:8080",
            UrlScope::Loopback,
        ),
        (
            "http://10.0.0.5:8080",
            "http://10.0.0.5:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://172.16.0.1:8080",
            "http://172.16.0.1:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://172.31.255.254:8080",
            "http://172.31.255.254:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://192.168.1.50:8080/",
            "http://192.168.1.50:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://169.254.10.2:8080",
            "http://169.254.10.2:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://[fd12:3456:789a::1]:8080",
            "http://[fd12:3456:789a::1]:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://[fe80::1]:8080",
            "http://[fe80::1]:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://[::ffff:192.168.1.50]:8080",
            "http://[::ffff:c0a8:132]:8080",
            UrlScope::PrivateLan,
        ),
        (
            "http://romm.local:8080/",
            "http://romm.local:8080",
            UrlScope::PrivateLan,
        ),
        ("http://nas.lan", "http://nas.lan", UrlScope::PrivateLan),
        (
            "http://romm.home.arpa/",
            "http://romm.home.arpa",
            UrlScope::PrivateLan,
        ),
        (
            "  https://romm.example.com/subpath///  ",
            "https://romm.example.com/subpath",
            UrlScope::Remote,
        ),
    ];

    for (raw, expected, scope) in cases {
        let normalized = validate_server_url(raw, false).unwrap_or_else(|e| {
            panic!("expected {raw:?} to be valid, got {e}");
        });
        assert_eq!(normalized.as_str(), expected, "raw={raw}");
        assert_eq!(normalized.scope(), scope, "raw={raw}");
    }
}

#[test]
fn url_validation_rejects_insecure_remote_and_malformed_urls() {
    for raw in [
        "http://romm.example.com",
        "http://172.32.0.1:8080",
        "http://203.0.113.10:8080",
        "http://[2001:db8::1]:8080",
    ] {
        let err = validate_server_url(raw, false).expect_err("must reject remote HTTP");
        assert!(
            matches!(err, RommError::InsecureRemoteUrl),
            "expected InsecureRemoteUrl for {raw}, got {err:?}"
        );
        let allowed = validate_server_url(raw, true).expect("opt-in remote HTTP allowed");
        assert_eq!(allowed.scope(), UrlScope::Remote);
    }

    for invalid in [
        "",
        "   ",
        "ftp://romm.local",
        "romm.local:8080",
        "https://user:pass@romm.local",
        "https://romm.local?token=1",
        "https://romm.local#section",
    ] {
        let err = validate_server_url(invalid, true).expect_err("must reject malformed URL");
        assert!(
            matches!(err, RommError::InvalidUrl(_)),
            "expected InvalidUrl for {invalid:?}, got {err:?}"
        );
    }
}

#[test]
fn debug_output_redacts_api_token() {
    let url = validate_server_url("http://127.0.0.1:8080", false).unwrap();
    let secret = "rmm_super_secret_token_value_12345";
    let config = ClientConfig::new(url, secret);
    let config_dbg = format!("{config:?}");
    assert!(!config_dbg.contains(secret));
    assert!(config_dbg.contains("<redacted>"));

    let client = Client::new(config).unwrap();
    let client_dbg = format!("{client:?}");
    assert!(!client_dbg.contains(secret));
    assert!(client_dbg.contains("<redacted>"));
}

#[test]
fn models_handle_missing_and_null_fields_and_helpers() {
    let platform: Platform = serde_json::from_value(json!({
        "id": 4,
        "slug": "sfam",
        "fs_slug": "snes",
        "name": "Super Famicom",
        "custom_name": "  ",
        "display_name": "Super Nintendo",
        "rom_count": null,
        "fs_size_bytes": null,
        "missing_from_fs": null
    }))
    .unwrap();
    assert_eq!(platform.label(), "Super Nintendo");
    assert_eq!(platform.rom_count, 0);
    assert!(!platform.missing_from_fs);

    let rom: Rom = serde_json::from_value(json!({
        "id": 99,
        "platform_id": 4,
        "fs_name": "Super Mario #1 (USA).sfc",
        "fs_name_no_ext": "Super Mario #1 (USA)",
        "fs_name_no_tags": "Super Mario #1",
        "fs_size_bytes": null,
        "multi": null,
        "has_multiple_files": true,
        "files": null,
        "metadatum": null,
        "path_cover_large": "",
        "path_cover_small": "/assets/small.png",
        "url_cover": "https://cdn.example.com/cover.jpg",
        "ra_id": "12345",
        "md5_hash": "  deadbeef  "
    }))
    .unwrap();
    assert_eq!(rom.display_name(), "Super Mario #1");
    assert!(rom.is_multi_file());
    assert_eq!(rom.best_cover(), Some("/assets/small.png"));
    assert_eq!(rom.ra_id, Some(12345));
    assert_eq!(rom.md5_hash.as_deref(), Some("deadbeef"));

    let rom_nulls: Rom = serde_json::from_value(json!({
        "id": 100,
        "ra_id": null,
        "md5_hash": null
    }))
    .unwrap();
    assert_eq!(rom_nulls.ra_id, None);
    assert_eq!(rom_nulls.md5_hash, None);

    let rom_zero: Rom = serde_json::from_value(json!({
        "id": 101,
        "ra_id": 0,
        "md5_hash": "   "
    }))
    .unwrap();
    assert_eq!(rom_zero.ra_id, None);
    assert_eq!(rom_zero.md5_hash, None);
    assert_eq!(
        rom.content_api_path(),
        "/api/roms/99/content/Super%20Mario%20%231%20%28USA%29.sfc"
    );

    let file = RomFile {
        id: 12,
        rom_id: 99,
        file_name: "Disc 1 (USA).bin".into(),
        ..Default::default()
    };
    assert_eq!(
        file.content_api_path(),
        "/api/roms/12/files/content/Disc%201%20%28USA%29.bin"
    );

    let bare: PageResponse<u64> = serde_json::from_value(json!([1, 2, 3])).unwrap();
    assert!(bare.is_bare_array);
    assert_eq!(bare.items, vec![1, 2, 3]);
    assert_eq!(bare.total, Some(3));

    let paged: PageResponse<u64> = serde_json::from_value(json!({
        "items": [10, 20],
        "total": 42,
        "limit": 200,
        "offset": 0,
        "extra_unknown": true
    }))
    .unwrap();
    assert!(!paged.is_bare_array);
    assert_eq!(paged.items, vec![10, 20]);
    assert_eq!(paged.total, Some(42));
    assert_eq!(paged.limit, Some(200));
    assert_eq!(paged.offset, Some(0));
}

#[tokio::test]
async fn verify_connection_and_status_error_mapping() {
    let server = TestServer::start(|req| match req.header("authorization") {
        Some("Bearer rmm_valid") => Resp::json(json!({
            "id": 7,
            "username": "edward",
            "email": "edward@example.com",
            "role": "admin"
        })),
        Some("Bearer rmm_forbidden") => Resp::status(403),
        Some("Bearer rmm_crash") => Resp {
            status: 500,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: br#"{"detail":"database offline"}"#.to_vec(),
            ..Default::default()
        },
        _ => Resp::status(401),
    });

    let ok_client = test_client(&server.base(), "rmm_valid");
    let user = ok_client.verify_connection().await.unwrap();
    assert_eq!(user.id, 7);
    assert_eq!(user.username, "edward");

    let unauth = test_client(&server.base(), "rmm_wrong")
        .verify_connection()
        .await
        .expect_err("401 must fail");
    assert!(matches!(unauth, RommError::Unauthorized));
    assert!(!unauth.is_transient());

    let forbidden = test_client(&server.base(), "rmm_forbidden")
        .verify_connection()
        .await
        .expect_err("403 must fail");
    assert!(matches!(forbidden, RommError::Forbidden));
    assert!(!forbidden.is_transient());

    let server_err = test_client(&server.base(), "rmm_crash")
        .verify_connection()
        .await
        .expect_err("500 must fail");
    match &server_err {
        RommError::Http { status, message } => {
            assert_eq!(*status, 500);
            assert_eq!(message, "database offline");
        }
        other => panic!("expected Http 500, got {other:?}"),
    }
    assert!(server_err.is_transient());

    // Verify transport error is transient and strips the request URL.
    let closed_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    let dead_client = test_client(&format!("http://127.0.0.1:{closed_port}"), "rmm_valid");
    let net_err = dead_client
        .verify_connection()
        .await
        .expect_err("closed port must fail");
    assert!(matches!(net_err, RommError::Network(_)));
    assert!(net_err.is_transient());
    assert!(!net_err.to_string().contains("/api/users/me"));
}

#[tokio::test]
async fn platforms_and_rom_detail_endpoints() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/api/platforms" => Resp::json(json!([
            {
                "id": 1,
                "slug": "snes",
                "fs_slug": "snes",
                "name": "Super Nintendo",
                "libretro_slug": "Nintendo - Super Nintendo Entertainment System",
                "rom_count": 12
            }
        ])),
        "/api/roms/42" => Resp::json(json!({
            "id": 42,
            "platform_id": 1,
            "name": "Final Fantasy VII",
            "fs_name": "ff7",
            "multi": true,
            "files": [
                { "id": 101, "rom_id": 42, "file_name": "Disc 1.chd", "file_size_bytes": 400 },
                { "id": 102, "rom_id": 42, "file_name": "Disc 2.chd", "file_size_bytes": 500 }
            ],
            "metadatum": {
                "genres": ["RPG"],
                "companies": ["Square"],
                "first_release_date": 854668800
            }
        })),
        _ => Resp::status(404),
    });

    let client = test_client(&server.base(), "rmm_tok");
    let platforms = client.platforms().await.unwrap();
    assert_eq!(platforms.len(), 1);
    assert_eq!(platforms[0].slug, "snes");
    assert_eq!(platforms[0].rom_count, 12);

    let rom = client.rom_detail(42).await.unwrap();
    assert_eq!(rom.display_name(), "Final Fantasy VII");
    assert!(rom.is_multi_file());
    assert_eq!(rom.files.len(), 2);
    assert_eq!(rom.metadatum.genres, vec!["RPG"]);
}

#[tokio::test]
async fn platform_roms_paginates_and_handles_bare_array_fallback() {
    let total_roms = DEFAULT_PAGE_LIMIT * 2 + 17;
    let server = TestServer::start(move |req| {
        if req.path.starts_with("/api/roms?platform_id=5&") {
            let offset = req
                .path
                .split('&')
                .find_map(|p| p.strip_prefix("offset="))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let limit = req
                .path
                .split('&')
                .find_map(|p| p.strip_prefix("limit="))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(DEFAULT_PAGE_LIMIT);
            let end = (offset + limit).min(total_roms);
            let items: Vec<_> = (offset..end)
                .map(|i| {
                    json!({
                        "id": (i + 1) as u64,
                        "platform_id": 5,
                        "name": format!("Game {}", i + 1),
                        "fs_name": format!("game_{}.sfc", i + 1)
                    })
                })
                .collect();
            Resp::json(json!({
                "items": items,
                "total": total_roms,
                "limit": limit,
                "offset": offset
            }))
        } else if req.path.starts_with("/api/roms?platform_id=9&") {
            Resp::json(json!([
                { "id": 1, "platform_id": 9, "name": "Bare One", "fs_name": "one.nes" },
                { "id": 2, "platform_id": 9, "name": "Bare Two", "fs_name": "two.nes" }
            ]))
        } else {
            Resp::status(404)
        }
    });

    let client = test_client(&server.base(), "rmm_page");
    let page_updates = parking_lot::Mutex::new(Vec::new());
    let roms = client
        .platform_roms(5, |fetched, total| {
            page_updates.lock().push((fetched, total));
        })
        .await
        .unwrap();
    assert_eq!(roms.len(), total_roms);
    assert_eq!(roms.first().map(|r| r.id), Some(1));
    assert_eq!(roms.last().map(|r| r.id), Some(total_roms as u64));
    assert_eq!(
        *page_updates.lock(),
        vec![
            (DEFAULT_PAGE_LIMIT, Some(total_roms)),
            (DEFAULT_PAGE_LIMIT * 2, Some(total_roms)),
            (total_roms, Some(total_roms)),
        ]
    );

    let bare_roms = client.platform_roms(9, |_, _| {}).await.unwrap();
    assert_eq!(bare_roms.len(), 2);
    assert_eq!(bare_roms[0].display_name(), "Bare One");
    // 3 paged requests + 1 bare request = 4 total.
    assert_eq!(server.requests().len(), 4);
}

#[tokio::test]
async fn platform_roms_sends_both_filter_keys_and_drops_other_platforms() {
    // Mimics a server that ignores the platform filter and answers every
    // `/api/roms` request with its whole library.
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/roms?") {
            Resp::json(json!({
                "items": [
                    { "id": 1, "platform_id": 4, "name": "Bloodborne", "fs_name": "bb.pkg" },
                    { "id": 2, "platform_id": 7, "name": "Zelda", "fs_name": "zelda.sfc" },
                    { "id": 3, "name": "No platform field", "fs_name": "unknown.bin" }
                ],
                "total": 3,
                "limit": 200,
                "offset": 0
            }))
        } else {
            Resp::status(404)
        }
    });

    let client = test_client(&server.base(), "rmm_filter");
    let roms = client.platform_roms(4, |_, _| {}).await.unwrap();
    let ids: Vec<u64> = roms.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![1, 3]);

    let requests = server.requests();
    let path = &requests.first().expect("one request").path;
    assert!(
        path.contains("platform_id=4&"),
        "legacy key missing: {path}"
    );
    assert!(
        path.contains("platform_ids=4&"),
        "RomM 4.x key missing: {path}"
    );
}

#[tokio::test]
async fn download_file_supports_fresh_resumed_fallback_200_and_cancel() {
    let payload: Vec<u8> = (0..(64 * 1024u32)).map(|i| (i % 251) as u8).collect();
    let payload_range = payload.clone();
    let payload_no_range = payload.clone();
    let payload_slow = payload.clone();

    let server = TestServer::start(move |req| {
        if req.header("authorization") != Some("Bearer rmm_dl") {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/api/roms/1/content/rom.sfc" => serve_bytes(req, &payload_range, true),
            "/api/roms/2/content/no_range.sfc" => serve_bytes(req, &payload_no_range, false),
            "/api/roms/3/content/slow.sfc" => {
                let mut r = serve_bytes(req, &payload_slow, false);
                r.chunk_delay = Some(Duration::from_millis(25));
                r
            }
            _ => Resp::status(404),
        }
    });

    let client = test_client(&server.base(), "rmm_dl");
    let dir = tempfile::tempdir().unwrap();

    // 1. Fresh download.
    let fresh_part = dir.path().join("fresh.sfc.part");
    let progress_calls = AtomicUsize::new(0);
    let outcome = client
        .download_file(
            "/api/roms/1/content/rom.sfc",
            &fresh_part,
            payload.len() as u64,
            false,
            |p| {
                progress_calls.fetch_add(1, Ordering::Relaxed);
                assert_eq!(p.total_bytes, Some(payload.len() as u64));
            },
            || false,
        )
        .await
        .unwrap();
    assert_eq!(
        outcome,
        DownloadOutcome {
            bytes_written: payload.len() as u64,
            total_bytes: Some(payload.len() as u64),
            resumed: false,
            file_name: None,
        }
    );
    assert!(progress_calls.load(Ordering::Relaxed) > 0);
    assert_eq!(std::fs::read(&fresh_part).unwrap(), payload);

    // 2. Resumed download via HTTP 206 Partial Content.
    let resume_part = dir.path().join("resume.sfc.part");
    let prefix_len = 20_000usize;
    std::fs::write(&resume_part, &payload[..prefix_len]).unwrap();
    let resumed = client
        .download_file(
            "/api/roms/1/content/rom.sfc",
            &resume_part,
            payload.len() as u64,
            true,
            |_| {},
            || false,
        )
        .await
        .unwrap();
    assert_eq!(
        resumed,
        DownloadOutcome {
            bytes_written: payload.len() as u64,
            total_bytes: Some(payload.len() as u64),
            resumed: true,
            file_name: None,
        }
    );
    assert_eq!(std::fs::read(&resume_part).unwrap(), payload);
    assert!(
        server
            .requests()
            .iter()
            .any(|r| r.header("range") == Some("bytes=20000-"))
    );

    // 3. Server ignores Range and replies 200 OK -> truncates stale bytes cleanly.
    let fallback_part = dir.path().join("fallback.sfc.part");
    std::fs::write(&fallback_part, b"stale partial garbage").unwrap();
    let fallback = client
        .download_file(
            "/api/roms/2/content/no_range.sfc",
            &fallback_part,
            payload.len() as u64,
            true,
            |_| {},
            || false,
        )
        .await
        .unwrap();
    assert!(!fallback.resumed);
    assert_eq!(fallback.bytes_written, payload.len() as u64);
    assert_eq!(std::fs::read(&fallback_part).unwrap(), payload);

    // 4. Mid-stream cancellation.
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_on_progress = cancel_flag.clone();
    let cancel_check = cancel_flag.clone();
    let cancel_part = dir.path().join("cancel.sfc.part");
    let err = client
        .download_file(
            "/api/roms/3/content/slow.sfc",
            &cancel_part,
            payload.len() as u64,
            false,
            move |_| {
                cancel_on_progress.store(true, Ordering::SeqCst);
            },
            move || cancel_check.load(Ordering::SeqCst),
        )
        .await
        .expect_err("cancelled download must fail");
    assert!(matches!(err, RommError::Cancelled));
}

#[tokio::test]
async fn fetch_cover_sends_bearer_only_to_same_origin_and_enforces_size_cap() {
    let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-body".to_vec();
    let jpg_bytes = b"\xFF\xD8\xFF\xE0fake-jpg-body".to_vec();

    let png_clone = png_bytes.clone();
    let romm_server = TestServer::start(move |req| match req.path.as_str() {
        "/assets/romm/cover.png" => {
            if req.header("authorization") != Some("Bearer rmm_secret") {
                return Resp::status(401);
            }
            Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "image/png".into())],
                body: png_clone.clone(),
                ..Default::default()
            }
        }
        "/assets/romm/huge.png" => Resp {
            status: 200,
            headers: vec![
                ("Content-Type".into(), "image/png".into()),
                ("Content-Length".into(), (MAX_COVER_BYTES + 1).to_string()),
            ],
            body: Vec::new(),
            ..Default::default()
        },
        _ => Resp::status(404),
    });

    let jpg_clone = jpg_bytes.clone();
    let third_party_server = TestServer::start(move |_req| Resp {
        status: 200,
        headers: vec![("Content-Type".into(), "image/jpeg".into())],
        body: jpg_clone.clone(),
        ..Default::default()
    });

    let client = test_client(&romm_server.base(), "rmm_secret");

    // Relative cover on RomM server gets Authorization header.
    let relative = client.fetch_cover("/assets/romm/cover.png").await.unwrap();
    assert_eq!(relative.bytes, png_bytes);
    assert_eq!(relative.extension, "png");

    // External cover (different port => different origin) MUST NOT receive Authorization.
    let external_url = third_party_server.url("/external/cover.jpg");
    let external = client.fetch_cover(&external_url).await.unwrap();
    assert_eq!(external.bytes, jpg_bytes);
    assert_eq!(external.extension, "jpg");

    // Protocol-relative cover pointing to external origin MUST NOT receive Authorization.
    let proto_relative = format!("//{}/proto-rel/cover.jpg", third_party_server.addr);
    let _ = client.fetch_cover(&proto_relative).await.unwrap();

    let third_party_reqs = third_party_server.requests();
    assert_eq!(third_party_reqs.len(), 2);
    for req in &third_party_reqs {
        assert_eq!(
            req.header("authorization"),
            None,
            "Authorization header leaked to third-party cover host on {}",
            req.path
        );
    }

    // Cover larger than MAX_COVER_BYTES is rejected.
    let too_big = client
        .fetch_cover("/assets/romm/huge.png")
        .await
        .expect_err("oversized cover must be rejected");
    assert!(matches!(
        too_big,
        RommError::CoverTooLarge {
            limit: MAX_COVER_BYTES
        }
    ));
}

#[test]
fn tofu_fingerprint_and_pinning_policy() {
    let fp_a = cert_fingerprint(b"self-signed-cert-a");
    let fp_b = cert_fingerprint(b"self-signed-cert-b");
    assert_eq!(fp_a.len(), 32 * 3 - 1);
    assert!(fp_a.split(':').all(|p| p.len() == 2));
    assert_ne!(fp_a, fp_b);

    // Normalization accepts lowercase and colon-free hex.
    let no_colons = fp_a.replace(':', "").to_ascii_lowercase();
    assert_eq!(normalize_fingerprint(&no_colons), Some(fp_a.clone()));
    assert_eq!(normalize_fingerprint("  short  "), None);
    assert_eq!(normalize_fingerprint(&"Z".repeat(64)), None);

    // Invalid pin rejected when building Client.
    let url = validate_server_url("https://romm.local", false).unwrap();
    let bad_cfg = ClientConfig::new(url.clone(), "rmm_tok").with_tls_mode(TlsMode::Pinned {
        expected_sha256: Some("not-a-valid-sha256".into()),
    });
    assert!(matches!(
        Client::new(bad_cfg),
        Err(RommError::InvalidConfig(_))
    ));

    // Unpinned mode surfaces UntrustedCertificate with leaf SHA-256.
    let unpinned = RommCertVerifier::new(&TlsMode::Pinned {
        expected_sha256: None,
    })
    .unwrap();
    assert!(unpinned.tls_config().is_ok());
    let rej = unpinned
        .check_pin_der(b"self-signed-cert-a")
        .expect_err("unpinned self-signed cert must require confirmation");
    assert_eq!(
        rej,
        CertRejection::Untrusted {
            sha256: fp_a.clone()
        }
    );
    assert!(matches!(
        rej.into_romm_error(),
        RommError::UntrustedCertificate { sha256 } if sha256 == fp_a
    ));
    assert_eq!(unpinned.observed_sha256(), Some(fp_a.clone()));

    // Pinned mode accepts matching cert (even when supplied lowercase without colons)
    // and rejects a different cert with CertificateChanged.
    let pinned = RommCertVerifier::new(&TlsMode::Pinned {
        expected_sha256: Some(no_colons),
    })
    .unwrap();
    assert!(pinned.tls_config().is_ok());
    assert!(pinned.check_pin_der(b"self-signed-cert-a").is_ok());
    let changed = pinned
        .check_pin_der(b"self-signed-cert-b")
        .expect_err("changed cert must be rejected");
    assert_eq!(
        changed,
        CertRejection::Changed {
            expected: fp_a.clone(),
            actual: fp_b.clone(),
        }
    );
    assert!(matches!(
        changed.clone().into_romm_error(),
        RommError::CertificateChanged { expected, actual }
            if expected == fp_a && actual == fp_b
    ));

    // Error-chain extraction recovers CertRejection from rustls::Error.
    let rustls_err = rustls::Error::InvalidCertificate(rustls::CertificateError::Other(
        rustls::OtherError(Arc::new(changed.clone())),
    ));
    assert_eq!(extract_cert_rejection(&rustls_err), Some(changed));

    // System verifier config also initializes cleanly.
    let system = RommCertVerifier::new(&TlsMode::System).unwrap();
    assert!(system.tls_config().is_ok());
    assert!(Client::new(ClientConfig::new(url, "rmm_tok")).is_ok());
}

#[tokio::test]
async fn platform_roms_enforces_pagination_limit_and_custom_dns_resolver() {
    // 1. Misbehaving server that never advances pagination hits max_pages.
    let loop_server = TestServer::start(|_| {
        let items: Vec<_> = (0..DEFAULT_PAGE_LIMIT)
            .map(|i| json!({ "id": (i + 1) as u64, "platform_id": 1, "fs_name": "loop.sfc" }))
            .collect();
        Resp::json(json!({
            "items": items,
            "total": 999_999,
            "limit": DEFAULT_PAGE_LIMIT,
            "offset": 0
        }))
    });
    let client = test_client(&loop_server.base(), "rmm_loop");
    let err = client
        .platform_roms_bounded(1, 3, |_, _| {})
        .await
        .expect_err("infinite pagination must terminate");
    assert!(matches!(
        err,
        RommError::PaginationLimitExceeded { max_pages: 3 }
    ));

    // 2. Custom DNS resolver is invoked when resolving non-IP hostnames.
    struct StaticLoopbackResolver {
        addr: std::net::SocketAddr,
        hits: Arc<AtomicUsize>,
    }

    impl reqwest::dns::Resolve for StaticLoopbackResolver {
        fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
            self.hits.fetch_add(1, Ordering::SeqCst);
            let addr = self.addr;
            Box::pin(async move { Ok(Box::new(std::iter::once(addr)) as reqwest::dns::Addrs) })
        }
    }

    let server = TestServer::start(|_| Resp::json(json!({ "id": 1, "username": "dns_ok" })));
    let hits = Arc::new(AtomicUsize::new(0));
    let resolver = Arc::new(StaticLoopbackResolver {
        addr: server.addr,
        hits: hits.clone(),
    });
    let url =
        validate_server_url(&format!("http://romm.local:{}", server.addr.port()), false).unwrap();
    let dns_client =
        Client::new(ClientConfig::new(url, "rmm_dns").with_dns_resolver(resolver)).unwrap();
    let user = dns_client.verify_connection().await.unwrap();
    assert_eq!(user.username, "dns_ok");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn fetch_cover_preserves_subpath_prefix_and_isolates_external_verifier_state() {
    let png_bytes = b"\x89PNG\r\n\x1a\nsubpath-png".to_vec();
    let png_clone = png_bytes.clone();
    let romm_server = TestServer::start(move |req| match req.path.as_str() {
        "/romm/assets/romm/cover.png" => {
            if req.header("authorization") != Some("Bearer rmm_sub") {
                return Resp::status(401);
            }
            Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "image/png".into())],
                body: png_clone.clone(),
                ..Default::default()
            }
        }
        _ => Resp::status(404),
    });

    let jpg_bytes = b"\xFF\xD8\xFF\xE0ext-jpg".to_vec();
    let jpg_clone = jpg_bytes.clone();
    let ext_server = TestServer::start(move |_req| Resp {
        status: 200,
        headers: vec![("Content-Type".into(), "image/jpeg".into())],
        body: jpg_clone.clone(),
        ..Default::default()
    });

    // Subpath base URL preserves `/romm` prefix for single-slash relative covers,
    // avoids double-prefixing when already prefixed, and keeps `//` and `/\` external.
    let sub_base = format!("{}/romm/", romm_server.base());
    let sub_url = validate_server_url(&sub_base, false).unwrap();
    assert_eq!(
        sub_url
            .resolve_cover_url("/assets/romm/cover.png")
            .unwrap()
            .as_str(),
        format!("{}/romm/assets/romm/cover.png", romm_server.base())
    );
    assert_eq!(
        sub_url
            .resolve_cover_url("/romm/assets/romm/cover.png")
            .unwrap()
            .as_str(),
        format!("{}/romm/assets/romm/cover.png", romm_server.base())
    );
    assert!(
        !sub_url.same_origin(
            &sub_url
                .resolve_cover_url(&format!("/\\{}/cover.jpg", ext_server.addr))
                .unwrap()
        )
    );

    let sub_client = Client::new(ClientConfig::new(sub_url, "rmm_sub")).unwrap();
    let cover = sub_client
        .fetch_cover("/assets/romm/cover.png")
        .await
        .unwrap();
    assert_eq!(cover.bytes, png_bytes);
    let already_prefixed = sub_client
        .fetch_cover("/romm/assets/romm/cover.png")
        .await
        .unwrap();
    assert_eq!(already_prefixed.bytes, png_bytes);

    // Pinned client: external cover uses separate system-TLS client, never
    // pollutes observed_cert_sha256(), and external connect errors never
    // surface or consume a pending RomM cert rejection.
    let pin = cert_fingerprint(b"romm-lan-cert");
    let pinned_url = validate_server_url(&romm_server.base(), false).unwrap();
    let pinned_client = Client::new(ClientConfig::new(pinned_url, "rmm_pin").with_tls_mode(
        TlsMode::Pinned {
            expected_sha256: Some(pin),
        },
    ))
    .unwrap();

    let ext_cover = pinned_client
        .fetch_cover(&ext_server.url("/cdn/cover.jpg"))
        .await
        .unwrap();
    assert_eq!(ext_cover.bytes, jpg_bytes);
    assert_eq!(pinned_client.observed_cert_sha256(), None);
    assert_eq!(ext_server.requests()[0].header("authorization"), None);

    // Seed a pending rejection on the RomM verifier, then hit a dead external
    // port: external error must stay RommError::Network and leave verifier alone.
    let verifier = pinned_client.verifier().unwrap();
    assert!(verifier.check_pin_der(b"wrong-romm-cert").is_err());

    let closed_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    let ext_err = pinned_client
        .fetch_cover(&format!("http://127.0.0.1:{closed_port}/cover.jpg"))
        .await
        .expect_err("closed external cover port must fail");
    assert!(matches!(ext_err, RommError::Network(_)));

    // Clearing the rejection ensures subsequent non-TLS connect errors on the
    // RomM client also report RommError::Network instead of stale cert errors.
    verifier.clear_last_rejection();
    let dead_romm_url =
        validate_server_url(&format!("http://127.0.0.1:{closed_port}"), false).unwrap();
    let dead_romm = Client::new(ClientConfig::new(dead_romm_url, "rmm_pin").with_tls_mode(
        TlsMode::Pinned {
            expected_sha256: Some(cert_fingerprint(b"romm-lan-cert")),
        },
    ))
    .unwrap();
    let dead_verifier = dead_romm.verifier().unwrap();
    assert!(dead_verifier.check_pin_der(b"different-cert").is_err());
    dead_verifier.clear_last_rejection();
    let net_err = dead_romm
        .verify_connection()
        .await
        .expect_err("dead RomM port must fail");
    assert!(matches!(net_err, RommError::Network(_)));
}
