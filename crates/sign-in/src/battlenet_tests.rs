use super::*;

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456789";

fn account_args(list: &[&str]) -> Result<Args> {
    parse_args_for(Mode::Account, list.iter().map(|s| s.to_string()))
}

fn services_args(list: &[&str]) -> Result<Args> {
    parse_args_for(Mode::Services, list.iter().map(|s| s.to_string()))
}

fn cookie(name: &str, value: &str, domain: &str) -> SessionCookie {
    SessionCookie {
        name: name.to_string(),
        value: value.to_string(),
        domain: domain.to_string(),
        path: "/".to_string(),
        secure: true,
        http_only: true,
        expires: None,
    }
}

#[test]
fn parses_arguments_and_validates_trusted_hosts() {
    let default = account_args(&[]).expect("default account args");
    assert_eq!(default.url, DEFAULT_URL);
    assert_eq!(default.title, "Sign in to Battle.net");

    let custom = account_args(&[
        "--url",
        "https://us.account.battle.net/login/en/",
        "--title",
        "Battle.net",
    ])
    .expect("custom account args");
    assert_eq!(custom.url, "https://us.account.battle.net/login/en/");
    assert_eq!(custom.title, "Battle.net");

    assert!(is_trusted(
        "https://account.battle.net/oauth2/authorization/account-settings"
    ));
    assert!(is_trusted("https://eu.battle.net/login/"));
    assert!(is_trusted("https://battle.net/"));

    assert!(account_args(&["--url", "http://account.battle.net/login"]).is_err());
    assert!(account_args(&["--url", "https://evil.example/login"]).is_err());
    assert!(account_args(&["--url", "https://evilbattle.net/login"]).is_err());
    assert!(account_args(&["--url", "https://account.battle.net.evil.example/"]).is_err());
    assert!(account_args(&["--url", "https://user@account.battle.net/"]).is_err());
    assert!(account_args(&["--url", "https://account.battle.net:8443/"]).is_err());
    assert!(account_args(&["--url", "https://.battle.net/"]).is_err());
    assert!(account_args(&["--url", "https://foo..battle.net/"]).is_err());
    assert!(account_args(&["--url"]).is_err());
    assert!(account_args(&["--bogus"]).is_err());
}

#[test]
fn parses_services_arguments_and_checkpoint_urls() {
    assert_eq!(BATTLENET_SERVICES_FLAG, "--battlenet-services");

    let default = services_args(&[]).expect("default services args");
    assert_eq!(default.url, SERVICES_DEFAULT_URL);
    assert_eq!(default.title, "Sign in to Battle.net");

    let checkpoint = services_args(&[
        "--url",
        "https://us.account.battle.net/login/challenge/abc123?app=app",
        "--title",
        "Verify Battle.net sign-in",
    ])
    .expect("checkpoint url");
    assert_eq!(
        checkpoint.url,
        "https://us.account.battle.net/login/challenge/abc123?app=app"
    );
    assert_eq!(checkpoint.title, "Verify Battle.net sign-in");

    assert!(services_args(&["--url", "http://localhost:0/?ST=US-0123456789abcdef"]).is_err());
    assert!(services_args(&["--url", "https://evil.example/login/challenge/"]).is_err());
}

#[test]
fn extracts_st_token_from_trusted_and_loopback_grants_only() {
    for url in [
        format!("https://account.battle.net/?ST={SAMPLE_ST}&flowTrackingId=x#top"),
        format!("https://us.account.battle.net/login/en/?app=app&ST={SAMPLE_ST}"),
        format!("https://eu.account.battle.net/login/challenge/?ST={SAMPLE_ST}"),
        format!("http://localhost:0/?ST={SAMPLE_ST}"),
        format!("http://localhost/?ST={SAMPLE_ST}&app=app"),
        format!("http://127.0.0.1:0/?ST={SAMPLE_ST}"),
        format!("http://[::1]:0/?ST={SAMPLE_ST}"),
    ] {
        assert_eq!(
            extract_st_token(&url).as_deref(),
            Some(SAMPLE_ST),
            "expected token from {url}"
        );
    }

    let too_long = "A".repeat(129);
    for url in [
        "https://account.battle.net/".to_string(),
        "https://account.battle.net/?ST=".to_string(),
        "https://account.battle.net/?ST=short-123".to_string(),
        format!("https://account.battle.net/?ST={too_long}"),
        "https://account.battle.net/?ST=US-01%220123456789abcdef".to_string(),
        format!("https://account.battle.net/?LAST={SAMPLE_ST}"),
        format!("https://account.battle.net/#ST={SAMPLE_ST}"),
        format!("http://account.battle.net/?ST={SAMPLE_ST}"),
        format!("https://evil.example/?ST={SAMPLE_ST}"),
        format!("https://battle.net.evil.example/?ST={SAMPLE_ST}"),
        format!("http://localhost.evil.example/?ST={SAMPLE_ST}"),
        format!("http://user@localhost:0/?ST={SAMPLE_ST}"),
    ] {
        assert_eq!(extract_st_token(&url), None, "must reject {url}");
    }
}

#[test]
fn keeps_site_wide_cookies_shared_with_subdomains() {
    let site_bnet = wry::cookie::Cookie::build(("web.id", "tok-1"))
        .domain(".battle.net")
        .path("/")
        .secure(true)
        .http_only(true)
        .build();
    let site_bliz = wry::cookie::Cookie::build(("blz_pref", "enUS"))
        .domain(".blizzard.com")
        .path("/")
        .secure(true)
        .build();
    let host_only = wry::cookie::Cookie::build(("SESSIONID", "sess-1"))
        .domain("account.battle.net")
        .path("/")
        .secure(true)
        .http_only(true)
        .build();
    let oauth_only = wry::cookie::Cookie::build(("oauth.state", "o1"))
        .domain("oauth.battle.net")
        .path("/")
        .secure(true)
        .build();
    let regional_only = wry::cookie::Cookie::build(("login.state", "r1"))
        .domain("us.account.battle.net")
        .path("/login")
        .secure(true)
        .build();
    let no_domain = wry::cookie::Cookie::build(("XSRF-TOKEN", "xsrf-1"))
        .path("/")
        .build();

    assert_eq!(session_cookie(&site_bnet).domain, ".battle.net");
    assert_eq!(session_cookie(&site_bliz).domain, ".blizzard.com");
    assert_eq!(session_cookie(&host_only).domain, "account.battle.net");
    assert_eq!(session_cookie(&oauth_only).domain, "oauth.battle.net");
    assert_eq!(
        session_cookie(&regional_only).domain,
        "us.account.battle.net"
    );
    assert_eq!(session_cookie(&no_domain).domain, "account.battle.net");
}

#[test]
fn builds_filtered_deduplicated_cookie_payload() {
    let payload = build_payload(&[
        cookie("SESSION", "old-val", "account.battle.net"),
        cookie("SESSION", "new-val", "ACCOUNT.BATTLE.NET"),
        cookie("BA-tassadar", "abc123", ".battle.net"),
        cookie("blz_pref", "enUS", ".blizzard.com"),
        cookie("oauth_other", "drop-me", "accounts.google.com"),
        cookie("bad;name", "val", "account.battle.net"),
        cookie("badval", "a;b", "account.battle.net"),
        cookie("empty", "   ", "account.battle.net"),
    ])
    .expect("valid payload");

    let parsed: serde_json::Value = serde_json::from_str(&payload).expect("valid json");
    let list = parsed["cookies"].as_array().expect("cookies array");
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["name"], "SESSION");
    assert_eq!(list[0]["value"], "new-val");
    assert_eq!(list[0]["domain"], "account.battle.net");
    assert_eq!(list[0]["path"], "/");
    assert_eq!(list[0]["secure"], true);
    assert_eq!(list[0]["http_only"], true);
    assert_eq!(list[1]["name"], "BA-tassadar");
    assert_eq!(list[1]["domain"], ".battle.net");
    assert_eq!(list[2]["name"], "blz_pref");
    assert_eq!(list[2]["domain"], ".blizzard.com");

    assert_eq!(build_payload(&[]), None);
    assert_eq!(
        build_payload(&[cookie("third_party", "val", "example.com")]),
        None
    );
}

#[test]
fn builds_services_payload_with_st_token_and_optional_cookies() {
    let with_cookies = build_services_payload(
        SAMPLE_ST,
        &[
            cookie("SESSION", "val1", "account.battle.net"),
            cookie("third_party", "drop", "example.com"),
        ],
    )
    .expect("services payload with cookies");
    let parsed: serde_json::Value = serde_json::from_str(&with_cookies).expect("valid json");
    assert_eq!(parsed["st_token"], SAMPLE_ST);
    let list = parsed["cookies"].as_array().expect("cookies array");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "SESSION");

    let without_cookies =
        build_services_payload(SAMPLE_ST, &[]).expect("services payload without cookies");
    let parsed_empty: serde_json::Value =
        serde_json::from_str(&without_cookies).expect("valid json");
    assert_eq!(parsed_empty["st_token"], SAMPLE_ST);
    assert_eq!(parsed_empty["cookies"], json!([]));

    assert_eq!(build_services_payload("too-short", &[]), None);
    assert_eq!(
        build_services_payload("US-invalid_underscore_123456", &[]),
        None
    );
}

#[test]
fn auth_probe_never_reads_password_inputs_and_guards_origin() {
    assert!(CHECK_AUTH_SCRIPT.contains(r#"host !== "account.battle.net""#));
    assert!(CHECK_AUTH_SCRIPT.contains(r#"fetch("/api/""#));
    assert!(CHECK_AUTH_SCRIPT.contains(r#"credentials: "include""#));
    assert!(CHECK_AUTH_SCRIPT.contains("d.authenticated === true"));
    assert!(!CHECK_AUTH_SCRIPT.contains("password"));
    assert!(!CHECK_AUTH_SCRIPT.contains("querySelector"));
}

#[test]
fn enforces_ipc_origin_navigation_policy_and_cookie_expiry() {
    assert!(is_account_ipc_origin("https://account.battle.net/overview"));
    assert!(is_account_ipc_origin("HTTPS://ACCOUNT.BATTLE.NET/"));
    assert!(!is_account_ipc_origin(
        "https://us.account.battle.net/login/en/"
    ));
    assert!(!is_account_ipc_origin(
        "https://accounts.google.com/o/oauth2"
    ));
    assert!(!is_account_ipc_origin("http://account.battle.net/overview"));

    for allowed in [
        "https://us.account.battle.net/login/en/",
        "https://accounts.google.com/signin",
        "about:blank",
        "about:srcdoc",
        "blob:https://us.account.battle.net/1234-5678",
    ] {
        assert!(is_navigation_allowed(allowed), "should allow {allowed}");
    }
    for blocked in [
        "http://localhost:0/",
        "http://example.com/",
        "file:///etc/passwd",
        "data:text/html,hi",
        "javascript:alert(1)",
        "battlenet://launch",
        "blob:http://example.com/1234",
        "blob:blob:https://account.battle.net/1234",
    ] {
        assert!(!is_navigation_allowed(blocked), "should block {blocked}");
    }

    let mut c = cookie("bnet.pam", "tok", ".battle.net");
    c.path = "/login".to_string();
    c.expires = Some(1_900_000_000);
    let payload = build_payload(&[c]).expect("payload with expiry");
    let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(parsed["cookies"][0]["path"], "/login");
    assert_eq!(parsed["cookies"][0]["expires"], 1_900_000_000);
}
