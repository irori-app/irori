use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use irori_core::cmd_spec::CancellationToken;
use irori_settings_schema::DebridProvider;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::{DebridClient, DebridSource, sanitize_relative_path, validate_api_key};

struct RecordedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

type MockHandler =
    Arc<dyn Fn(&RecordedRequest) -> (u16, &'static str, String) + Send + Sync + 'static>;

async fn start_mock_server(handler: MockHandler) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        for line in head.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && buf.len() >= end + content_len
                    {
                        break;
                    }
                }
                let Some(end) = header_end else { return };
                let head = String::from_utf8_lossy(&buf[..end - 4]);
                let mut lines = head.lines();
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let mut headers = HashMap::new();
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let body = String::from_utf8_lossy(&buf[end..]).to_string();
                let req = RecordedRequest {
                    method,
                    path,
                    headers,
                    body,
                };
                let (status, reason, resp_body) = h(&req);
                let reply = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), handle)
}

#[test]
fn validates_api_keys_and_sanitizes_paths() {
    assert!(validate_api_key("").is_err());
    assert!(validate_api_key("   ").is_err());
    assert!(validate_api_key("abc\ndef").is_err());
    assert!(validate_api_key("tok en").is_err());
    assert_eq!(
        validate_api_key("  RD_TOKEN_123  ").unwrap(),
        "RD_TOKEN_123"
    );

    assert_eq!(
        sanitize_relative_path("/../../Game/Data/../pak0.pak").as_deref(),
        Some("Game/Data/pak0.pak")
    );
    assert_eq!(
        sanitize_relative_path(r"\MyGame\bin\game.exe").as_deref(),
        Some("MyGame/bin/game.exe")
    );
    assert_eq!(sanitize_relative_path("../.."), None);
}

#[tokio::test]
async fn real_debrid_full_flow_with_file_selection_and_caching_poll() {
    let stage = Arc::new(Mutex::new(0u32));
    let selected_payload = Arc::new(Mutex::new(String::new()));
    let deleted = Arc::new(Mutex::new(false));
    let stage_c = stage.clone();
    let sel_c = selected_payload.clone();
    let del_c = deleted.clone();

    let (base, server) = start_mock_server(Arc::new(move |req| {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer rd-secret-key")
        );
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/user") => (
                200,
                "OK",
                r#"{"username":"alice","type":"premium","premium":8640000}"#.into(),
            ),
            ("POST", "/torrents/addMagnet") => (
                201,
                "Created",
                r#"{"id":"RD123","uri":"https://api.real-debrid.com/rest/1.0/torrents/info/RD123"}"#
                    .into(),
            ),
            ("POST", "/torrents/selectFiles/RD123") => {
                *sel_c.lock().unwrap() = req.body.clone();
                (204, "No Content", String::new())
            }
            ("GET", "/torrents/info/RD123") => {
                let mut s = stage_c.lock().unwrap();
                *s += 1;
                match *s {
                    1 => (
                        200,
                        "OK",
                        r#"{"filename":"DemoGame","status":"waiting_files_selection","progress":0,"files":[{"id":1,"path":"/DemoGame/game.exe","bytes":100,"selected":0},{"id":2,"path":"/DemoGame/readme.txt","bytes":10,"selected":0}]}"#
                            .into(),
                    ),
                    2 => (
                        200,
                        "OK",
                        r#"{"filename":"DemoGame","status":"downloading","progress":55.5,"speed":1200000,"files":[]}"#
                            .into(),
                    ),
                    _ => (
                        200,
                        "OK",
                        r#"{"filename":"DemoGame","status":"downloaded","progress":100,"files":[{"id":1,"path":"/DemoGame/game.exe","bytes":100,"selected":1}],"links":["https://rd.example/l1"]}"#
                            .into(),
                    ),
                }
            }
            ("POST", "/unrestrict/link") => (
                200,
                "OK",
                r#"{"filename":"game.exe","filesize":100,"download":"https://cdn.example/game.exe"}"#
                    .into(),
            ),
            ("DELETE", "/torrents/delete/RD123") => {
                *del_c.lock().unwrap() = true;
                (204, "No Content", String::new())
            }
            _ => (404, "Not Found", r#"{"error":"unknown"}"#.into()),
        }
    }))
    .await;

    let cancel = CancellationToken::new();
    let client =
        DebridClient::with_base_url(DebridProvider::RealDebrid, "rd-secret-key".into(), &base)
            .unwrap()
            .with_poll_interval(Duration::from_millis(5));

    let account = client.verify_account(&cancel).await.unwrap();
    assert!(account.is_premium);
    assert_eq!(account.username.as_deref(), Some("alice"));
    assert_eq!(account.days_remaining, Some(100));

    let mut saw_caching = false;
    let res = client
        .resolve_until_ready(
            None,
            DebridSource::Magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"),
            &[1],
            &cancel,
            |u| {
                if u.caching {
                    saw_caching = true;
                    assert_eq!(u.progress_pct, Some(55.5));
                }
            },
        )
        .await
        .unwrap();

    assert!(saw_caching);
    assert_eq!(selected_payload.lock().unwrap().as_str(), "files=1");
    assert_eq!(res.remote_id, "RD123");
    assert_eq!(res.files.len(), 1);
    assert_eq!(res.files[0].relative_path, "DemoGame/game.exe");
    assert_eq!(res.files[0].download_url, "https://cdn.example/game.exe");

    client.delete_remote(&res.remote_id).await.unwrap();
    assert!(*deleted.lock().unwrap());
    server.abort();
}

#[tokio::test]
async fn torbox_flow_redacts_token_on_error_and_handles_cached_files() {
    let (base, server) = start_mock_server(Arc::new(|req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/user/me") => (
            200,
            "OK",
            r#"{"success":true,"data":{"email":"u@example.com","plan":2,"is_subscribed":true}}"#
                .into(),
        ),
        ("POST", "/torrents/createtorrent") => {
            assert!(req.body.contains("name=\"seed\""));
            assert!(req.body.contains("magnet:?xt="));
            (200, "OK", r#"{"success":true,"data":{"torrent_id":42}}"#.into())
        }
        ("GET", p) if p.starts_with("/torrents/mylist") => (
            200,
            "OK",
            r#"{"success":true,"data":{"name":"Pack","progress":1.0,"download_state":"cached","download_present":true,"files":[{"id":10,"name":"Pack/a.bin","short_name":"a.bin","size":500},{"id":11,"name":"Pack/b.bin","short_name":"b.bin","size":700}]}}"#
                .into(),
        ),
        ("GET", p) if p.starts_with("/torrents/requestdl") => {
            assert!(p.contains("file_id=11"));
            (
                200,
                "OK",
                r#"{"success":true,"data":"https://tb.cdn.example/b.bin"}"#.into(),
            )
        }
        ("POST", "/torrents/controltorrent") => (200, "OK", r#"{"success":true,"data":null}"#.into()),
        _ => (404, "Not Found", r#"{"success":false,"detail":"missing"}"#.into()),
    }))
    .await;

    let cancel = CancellationToken::new();
    let client =
        DebridClient::with_base_url(DebridProvider::TorBox, "tb-super-secret".into(), &base)
            .unwrap()
            .with_poll_interval(Duration::from_millis(5));

    let account = client.verify_account(&cancel).await.unwrap();
    assert!(account.is_premium);
    assert_eq!(account.plan_label.as_deref(), Some("Pro"));

    let res = client
        .resolve_until_ready(
            None,
            DebridSource::Magnet("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            &[2],
            &cancel,
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(res.files.len(), 1);
    assert_eq!(res.files[0].relative_path, "Pack/b.bin");
    assert_eq!(res.files[0].download_url, "https://tb.cdn.example/b.bin");

    client.delete_remote(&res.remote_id).await.unwrap();
    server.abort();

    // Ensure transport failure never leaks the API key query parameter.
    let dead = DebridClient::with_base_url(
        DebridProvider::TorBox,
        "tb-super-secret".into(),
        "http://127.0.0.1:1",
    )
    .unwrap();
    let err = dead.verify_account(&cancel).await.unwrap_err();
    let text = format!("{err:#}");
    assert!(!text.contains("tb-super-secret"), "secret leaked: {text}");
}

#[tokio::test]
async fn alldebrid_tree_files_and_auth_error() {
    let (base, server) = start_mock_server(Arc::new(|req| {
        if req.headers.get("authorization").map(String::as_str) != Some("Bearer ad-key") {
            return (
                401,
                "Unauthorized",
                r#"{"status":"error","error":{"code":"AUTH_BAD_APIKEY","message":"Bad key"}}"#.into(),
            );
        }
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", p) if p.starts_with("/user") => (
                200,
                "OK",
                r#"{"status":"success","data":{"user":{"username":"bob","isPremium":true,"premiumUntil":0}}}"#
                    .into(),
            ),
            ("POST", p) if p.starts_with("/magnet/upload/file") => (
                200,
                "OK",
                r#"{"status":"success","data":{"files":[{"id":99}]}}"#.into(),
            ),
            ("POST", p) if p.starts_with("/magnet/status") => (
                200,
                "OK",
                r#"{"status":"success","data":{"magnets":{"filename":"Indie","size":300,"status":"Ready","statusCode":4,"files":[{"n":"Indie","e":[{"n":"bin","e":[{"n":"play.exe","s":300,"l":"https://ad.lock/1"}]}]}]}}}"#
                    .into(),
            ),
            ("POST", p) if p.starts_with("/link/unlock") => (
                200,
                "OK",
                r#"{"status":"success","data":{"link":"https://ad.cdn.example/play.exe","filename":"play.exe","filesize":300}}"#
                    .into(),
            ),
            ("POST", p) if p.starts_with("/magnet/delete") => (
                200,
                "OK",
                r#"{"status":"success","data":{"message":"ok"}}"#.into(),
            ),
            _ => (404, "Not Found", String::new()),
        }
    }))
    .await;

    let cancel = CancellationToken::new();
    let bad =
        DebridClient::with_base_url(DebridProvider::AllDebrid, "wrong".into(), &base).unwrap();
    let err = bad.verify_account(&cancel).await.unwrap_err();
    assert!(format!("{err:#}").contains("401"));

    let client = DebridClient::with_base_url(DebridProvider::AllDebrid, "ad-key".into(), &base)
        .unwrap()
        .with_poll_interval(Duration::from_millis(5));
    let account = client.verify_account(&cancel).await.unwrap();
    assert!(account.is_premium);

    let res = client
        .resolve_until_ready(
            None,
            DebridSource::TorrentBytes {
                filename: "indie.torrent",
                bytes:
                    b"d4:infod4:name5:Indie12:piece lengthi16384e6:pieces20:01234567890123456789ee",
            },
            &[],
            &cancel,
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(res.files.len(), 1);
    assert_eq!(res.files[0].relative_path, "Indie/bin/play.exe");
    assert_eq!(res.files[0].download_url, "https://ad.cdn.example/play.exe");

    client.delete_remote(&res.remote_id).await.unwrap();
    server.abort();
}
