use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::{
    BASIC_AUTH, CLIENT_ID, Client, Endpoints, LOGIN_CAPTURE, NPSSO_LEN, OAUTH_USER_AGENT, PsnError,
    REDIRECT_URI, SCOPE, Tokens, X_REQUESTED_WITH, extract_npsso, identity_from_jwt,
    parse_play_duration,
};

const SAMPLE_NPSSO: &str = "0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789AB-_12";

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path_and_query: String,
    headers: HashMap<String, String>,
    body: String,
}

struct MockReply {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockReply {
    fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            reason: status_reason(status),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            reason: "Found",
            headers: vec![("Location".into(), location.into())],
            body: Vec::new(),
        }
    }
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

async fn spawn_mock_server<F>(handler: F) -> (String, Arc<Mutex<Vec<RecordedRequest>>>)
where
    F: Fn(&RecordedRequest) -> MockReply + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = recorded.clone();
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let recorded = recorded_clone.clone();
            let handler = handler.clone();
            tokio::spawn(async move {
                let Some(req) = read_http_request(&mut stream).await else {
                    return;
                };
                let reply = handler(&req);
                recorded.lock().await.push(req);
                let mut head = format!(
                    "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    reply.status,
                    reply.reason,
                    reply.body.len()
                );
                for (k, v) in reply.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&reply.body).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (format!("http://{addr}"), recorded)
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<RecordedRequest> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let header_text = String::from_utf8_lossy(&raw[..header_end - 4]);
    let mut lines = header_text.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path_and_query = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() - header_end < content_len {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&raw[header_end..raw.len().min(header_end + content_len)])
        .into_owned();
    Some(RecordedRequest {
        method,
        path_and_query,
        headers,
        body,
    })
}

fn make_jwt(payload_json: &str) -> String {
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.sig",
        enc.encode(r#"{"alg":"RS256"}"#),
        enc.encode(payload_json)
    )
}

#[test]
fn extracts_npsso_from_raw_and_json_inputs() {
    assert_eq!(SAMPLE_NPSSO.len(), NPSSO_LEN);
    assert_eq!(extract_npsso(SAMPLE_NPSSO).unwrap(), SAMPLE_NPSSO);
    assert_eq!(
        extract_npsso(&format!("  \"{SAMPLE_NPSSO}\"\n")).unwrap(),
        SAMPLE_NPSSO
    );
    assert_eq!(
        extract_npsso(&format!(r#"{{"npsso":"{SAMPLE_NPSSO}"}}"#)).unwrap(),
        SAMPLE_NPSSO
    );
    assert_eq!(
        extract_npsso(&format!("prefix {{\"npsso\": \"{SAMPLE_NPSSO}\"}} suffix")).unwrap(),
        SAMPLE_NPSSO
    );

    let re = regex::Regex::new(LOGIN_CAPTURE).unwrap();
    let sample_json = format!(r#"{{"npsso":"{SAMPLE_NPSSO}"}}"#);
    let cap = re
        .captures(&sample_json)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str());
    assert_eq!(cap, Some(SAMPLE_NPSSO));

    assert_eq!(extract_npsso(""), Err(PsnError::InvalidNpsso));
    assert_eq!(extract_npsso("too-short"), Err(PsnError::InvalidNpsso));
    assert_eq!(
        extract_npsso(r#"{"error":"invalid_grant"}"#),
        Err(PsnError::InvalidNpsso)
    );
    assert_eq!(
        extract_npsso(&format!("{}!", SAMPLE_NPSSO.get(..63).unwrap_or_default())),
        Err(PsnError::InvalidNpsso)
    );
}

#[test]
fn parses_iso8601_play_durations() {
    assert_eq!(parse_play_duration("PT0S"), Some(0));
    assert_eq!(parse_play_duration("PT59S"), Some(59));
    assert_eq!(parse_play_duration("PT45M"), Some(45 * 60));
    assert_eq!(
        parse_play_duration("PT12H34M56S"),
        Some(12 * 3600 + 34 * 60 + 56)
    );
    assert_eq!(parse_play_duration("PT120H"), Some(120 * 3600));
    assert_eq!(parse_play_duration("PT1H5S"), Some(3605));
    assert_eq!(parse_play_duration("PT"), None);
    assert_eq!(parse_play_duration(""), None);
    assert_eq!(parse_play_duration("P1DT2H"), None);
    assert_eq!(parse_play_duration("garbage"), None);
}

#[test]
fn decodes_identity_from_jwt_and_redacts_tokens_in_debug() {
    let jwt = make_jwt(r#"{"account_id":"1234567890","online_id":"TestPlayer"}"#);
    let id = identity_from_jwt(&jwt).unwrap();
    assert_eq!(id.account_id, "1234567890");
    assert_eq!(id.online_id.as_deref(), Some("TestPlayer"));
    assert!(identity_from_jwt("not-a-jwt").is_none());

    let tokens = Tokens {
        access_token: "super-secret-access-token".into(),
        refresh_token: Some("super-secret-refresh-token".into()),
        expires_in: 3600,
        refresh_token_expires_in: 5184000,
        token_type: Some("bearer".into()),
        scope: Some(SCOPE.into()),
    };
    let debug = format!("{tokens:?}");
    assert!(!debug.contains("super-secret-access-token"));
    assert!(!debug.contains("super-secret-refresh-token"));
}

#[tokio::test]
async fn login_with_npsso_sends_exact_params_headers_and_exchanges_code() {
    let (base, recorded) = spawn_mock_server(|req| {
        if req.path_and_query.starts_with("/api/authz/v3/oauth/authorize") {
            MockReply::redirect(&format!(
                "{REDIRECT_URI}?code=v3.AUTH_CODE_123&cid=test-cid"
            ))
        } else if req.path_and_query == "/api/authz/v3/oauth/token" {
            MockReply::json(
                200,
                r#"{"access_token":"tok_abc","refresh_token":"ref_xyz","expires_in":3600,"refresh_token_expires_in":5184000,"token_type":"bearer"}"#,
            )
        } else {
            MockReply::json(404, "{}")
        }
    })
    .await;

    let client = Client::with_endpoints(Endpoints::all_at(&base)).unwrap();
    let tokens = client
        .login_with_npsso(&format!(r#"{{"npsso":"{SAMPLE_NPSSO}"}}"#))
        .await
        .unwrap();
    assert_eq!(tokens.access_token, "tok_abc");
    assert_eq!(tokens.refresh_token.as_deref(), Some("ref_xyz"));
    assert_eq!(tokens.expires_in, 3600);

    let reqs = recorded.lock().await;
    assert_eq!(reqs.len(), 2);

    let auth_req = &reqs[0];
    assert_eq!(auth_req.method, "GET");
    assert_eq!(
        auth_req.headers.get("cookie").map(String::as_str),
        Some(format!("npsso={SAMPLE_NPSSO}").as_str())
    );
    assert_eq!(
        auth_req.headers.get("x-requested-with").map(String::as_str),
        Some(X_REQUESTED_WITH)
    );
    let parsed_auth =
        url::Url::parse(&format!("http://localhost{}", auth_req.path_and_query)).unwrap();
    let params: HashMap<String, String> = parsed_auth.query_pairs().into_owned().collect();
    assert_eq!(
        params.get("access_type").map(String::as_str),
        Some("offline")
    );
    assert_eq!(params.get("client_id").map(String::as_str), Some(CLIENT_ID));
    assert_eq!(
        params.get("device_base_font_size").map(String::as_str),
        Some("10")
    );
    assert_eq!(
        params.get("device_profile").map(String::as_str),
        Some("mobile")
    );
    assert_eq!(
        params.get("elements_visibility").map(String::as_str),
        Some("no_aclink")
    );
    assert_eq!(
        params.get("enable_scheme_error_code").map(String::as_str),
        Some("true")
    );
    assert_eq!(params.get("no_captcha").map(String::as_str), Some("true"));
    assert_eq!(
        params.get("PlatformPrivacyWs1").map(String::as_str),
        Some("minimal")
    );
    assert_eq!(
        params.get("redirect_uri").map(String::as_str),
        Some(REDIRECT_URI)
    );
    assert_eq!(
        params.get("response_type").map(String::as_str),
        Some("code")
    );
    assert_eq!(params.get("scope").map(String::as_str), Some(SCOPE));
    assert_eq!(
        params.get("service_entity").map(String::as_str),
        Some("urn:service-entity:psn")
    );
    assert_eq!(params.get("service_logo").map(String::as_str), Some("ps"));
    assert!(params.get("cid").is_some_and(|c| !c.is_empty()));

    let tok_req = &reqs[1];
    assert_eq!(tok_req.method, "POST");
    assert_eq!(
        tok_req.headers.get("authorization").map(String::as_str),
        Some(BASIC_AUTH)
    );
    assert_eq!(
        tok_req.headers.get("user-agent").map(String::as_str),
        Some(OAUTH_USER_AGENT)
    );
    let form: HashMap<String, String> = url::form_urlencoded::parse(tok_req.body.as_bytes())
        .into_owned()
        .collect();
    assert_eq!(
        form.get("code").map(String::as_str),
        Some("v3.AUTH_CODE_123")
    );
    assert_eq!(
        form.get("grant_type").map(String::as_str),
        Some("authorization_code")
    );
    assert_eq!(
        form.get("redirect_uri").map(String::as_str),
        Some(REDIRECT_URI)
    );
    assert_eq!(form.get("scope").map(String::as_str), Some(SCOPE));
    assert_eq!(form.get("token_format").map(String::as_str), Some("jwt"));
}

#[tokio::test]
async fn refresh_token_succeeds_and_maps_401_to_unauthorized() {
    let (base, _) = spawn_mock_server(|req| {
        if req.body.contains("refresh_token=good_refresh") {
            MockReply::json(
                200,
                r#"{"access_token":"new_tok","refresh_token":"new_ref","expires_in":3600}"#,
            )
        } else {
            MockReply::json(
                400,
                r#"{"error":"invalid_grant","error_description":"Refresh token expired"}"#,
            )
        }
    })
    .await;

    let client = Client::with_endpoints(Endpoints::all_at(&base)).unwrap();
    let refreshed = client.refresh_token("good_refresh").await.unwrap();
    assert_eq!(refreshed.access_token, "new_tok");
    assert_eq!(refreshed.refresh_token.as_deref(), Some("new_ref"));

    let err = client.refresh_token("bad_refresh").await.unwrap_err();
    assert_eq!(err, PsnError::Unauthorized("Refresh token expired".into()));
}

#[tokio::test]
async fn paginates_all_titles_and_parses_metadata() {
    let (base, recorded) = spawn_mock_server(|req| {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer my_access_jwt")
        );
        if req.path_and_query.contains("offset=0") {
            MockReply::json(
                200,
                r#"{
                    "titles": [
                        {
                            "titleId": "PPSA01341_00",
                            "name": "Astro's Playroom",
                            "imageUrl": "https://image.api.playstation.com/astro.png",
                            "category": "ps5_native_game",
                            "playCount": 14,
                            "firstPlayedDateTime": "2024-01-10T12:00:00Z",
                            "lastPlayedDateTime": "2025-02-01T18:30:00Z",
                            "playDuration": "PT10H30M15S"
                        }
                    ],
                    "nextOffset": 1,
                    "totalItemCount": 2
                }"#,
            )
        } else {
            MockReply::json(
                200,
                r#"{
                    "titles": [
                        {
                            "titleId": "CUSA00419_00",
                            "name": "Bloodborne",
                            "imageUrl": "https://image.api.playstation.com/bb.png",
                            "category": "ps4_game",
                            "playCount": 42,
                            "firstPlayedDateTime": "2020-05-01T00:00:00Z",
                            "lastPlayedDateTime": "2025-01-15T20:00:00Z",
                            "playDuration": "PT85H15M"
                        }
                    ],
                    "nextOffset": null,
                    "totalItemCount": 2
                }"#,
            )
        }
    })
    .await;

    let client = Client::with_endpoints(Endpoints::all_at(&base)).unwrap();
    let titles = client
        .all_titles_with_limit("my_access_jwt", 1)
        .await
        .unwrap();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles[0].title_id, "PPSA01341_00");
    assert_eq!(titles[0].display_name(), "Astro's Playroom");
    assert_eq!(titles[0].platform_label(), Some("PS5"));
    assert_eq!(titles[0].play_count, Some(14));
    assert_eq!(
        titles[0].play_duration_seconds(),
        Some(10 * 3600 + 30 * 60 + 15)
    );
    assert_eq!(titles[0].play_duration_minutes(), Some(630));

    assert_eq!(titles[1].title_id, "CUSA00419_00");
    assert_eq!(titles[1].platform_label(), Some("PS4"));
    assert_eq!(titles[1].play_count, Some(42));
    assert_eq!(titles[1].play_duration_minutes(), Some(85 * 60 + 15));

    assert_eq!(recorded.lock().await.len(), 2);
}

#[tokio::test]
async fn maps_rate_limit_429_and_401_errors() {
    let (base, _) = spawn_mock_server(|req| {
        if req.path_and_query.contains("offset=0") {
            MockReply {
                status: 429,
                reason: "Too Many Requests",
                headers: vec![("Retry-After".into(), "120".into())],
                body: Vec::new(),
            }
        } else {
            MockReply::json(401, r#"{"error":"unauthorized"}"#)
        }
    })
    .await;

    let client = Client::with_endpoints(Endpoints::all_at(&base)).unwrap();
    let err_429 = client.titles_page("tok", 0, 50).await.unwrap_err();
    assert_eq!(
        err_429,
        PsnError::RateLimited {
            retry_after_secs: Some(120)
        }
    );
    let err_401 = client.titles_page("tok", 1, 50).await.unwrap_err();
    assert!(matches!(err_401, PsnError::Unauthorized(_)));
}

#[tokio::test]
async fn rejects_oversized_response_bodies() {
    let (base, _) = spawn_mock_server(|_| MockReply {
        status: 200,
        reason: "OK",
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: vec![b' '; crate::MAX_AUTH_BYTES + 16],
    })
    .await;

    let client = Client::with_endpoints(Endpoints::all_at(&base)).unwrap();
    let err = client.exchange_code("code123").await.unwrap_err();
    assert_eq!(
        err,
        PsnError::ResponseTooLarge {
            limit: crate::MAX_AUTH_BYTES
        }
    );
}
