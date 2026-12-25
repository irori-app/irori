// SPDX-License-Identifier: GPL-3.0-or-later
//! Redirect-following web session renewal for `account.battle.net`.
//!
//! Supports two paths without ever logging tokens or cookies:
//! 1. OAuth cookie renewal via `LOGIN_AUTHORIZE_URL` (reuses long-lived login cookies).
//! 2. BGS SSO renewal via `https://{region}.account.battle.net/login/sso?token=<token>&ref=...`
//!    when opt-in Battle.net login services (`iroriBattlenetServices`) is enabled.

use reqwest::StatusCode;
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use url::Url;

use crate::account::cookies::{
    build_cookie_header, collect_set_cookies, is_account_cookie_domain, is_loopback_host, unix_now,
};
use crate::account::{AccountClient, DEFAULT_ACCOUNT_BASE_URL, LOGIN_AUTHORIZE_URL, SessionCookie};
use crate::error::{Error, Result};
use crate::game_token::GameToken;

/// Battle.net SSO handoff endpoint that converts a BGS `"App"` web token into
/// an authenticated `account.battle.net` browser session.
pub const SSO_URL: &str = "https://us.account.battle.net/login/sso";

/// Maximum redirect hops followed during an OAuth or SSO web session renewal.
const MAX_REDIRECTS: usize = 16;

/// Return the Battle.net SSO endpoint matching `web_token`'s regional cluster
/// prefix (`US-`, `EU-`, `KR-`), defaulting to `us.account.battle.net`.
pub fn sso_url_for_token(web_token: &GameToken) -> String {
    let host = web_token.region_host().unwrap_or("us");
    format!("https://{host}.account.battle.net/login/sso")
}

impl AccountClient {
    /// Exchange a one-time BGS `"App"` web token for fresh `account.battle.net`
    /// session cookies via the regional SSO endpoint, then verify `/api/`
    /// reports authenticated.
    pub async fn open_site_with_sso(&self, web_token: &GameToken) -> Result<Vec<SessionCookie>> {
        let (sso_base, next_url) = if self.base_url == DEFAULT_ACCOUNT_BASE_URL {
            (sso_url_for_token(web_token), LOGIN_AUTHORIZE_URL.to_owned())
        } else {
            (
                format!("{}/login/sso", self.base_url),
                format!("{}/oauth2/authorization/account-settings", self.base_url),
            )
        };
        let start = format!(
            "{sso_base}?token={}&ref={}",
            web_token.secret(),
            percent_encode(&next_url)
        );
        let jar = self
            .follow_session_redirects(&start, Vec::new(), "Battle.net SSO")
            .await?;
        let state = self.check_session(&jar).await?;
        if !state.authenticated {
            return Err(Error::SessionExpired);
        }
        Ok(jar)
    }

    /// Attempt to renew a short-lived `account.battle.net` `/api/` session by
    /// walking `LOGIN_AUTHORIZE_URL` with existing login cookies.
    pub async fn renew_web_session(
        &self,
        existing: &[SessionCookie],
    ) -> Result<Vec<SessionCookie>> {
        if existing.is_empty() {
            return Err(Error::SessionExpired);
        }
        let start = if self.base_url == DEFAULT_ACCOUNT_BASE_URL {
            LOGIN_AUTHORIZE_URL.to_owned()
        } else {
            format!("{}/oauth2/authorization/account-settings", self.base_url)
        };
        let jar = self
            .follow_session_redirects(&start, existing.to_vec(), "Battle.net session renewal")
            .await?;
        let state = self.check_session(&jar).await?;
        if !state.authenticated {
            return Err(Error::SessionExpired);
        }
        Ok(jar)
    }

    async fn follow_session_redirects(
        &self,
        start_url: &str,
        mut jar: Vec<SessionCookie>,
        context: &'static str,
    ) -> Result<Vec<SessionCookie>> {
        let mut current = Url::parse(start_url)
            .map_err(|_| Error::format(context, "invalid Battle.net session URL"))?;
        let allow_loopback = is_loopback_host(current.host_str().unwrap_or_default());

        for _ in 0..MAX_REDIRECTS {
            if !is_allowed_redirect_url(&current, allow_loopback) {
                return Err(Error::SessionExpired);
            }
            let mut req = self.client.get(current.clone());
            if let Some(header) = build_cookie_header(&current, &jar, unix_now()) {
                req = req.header(COOKIE, header);
            }
            let resp = req
                .send()
                .await
                .map_err(|err| Error::from_reqwest(context, err))?;

            collect_set_cookies(&current, resp.headers().get_all(SET_COOKIE), &mut jar);
            let status = resp.status();
            if !status.is_redirection() {
                if status.is_success() {
                    return Ok(jar);
                }
                if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                    return Err(Error::SessionExpired);
                }
                return Err(Error::Http {
                    context,
                    status: Some(status.as_u16()),
                    message: format!("HTTP status {}", status.as_u16()),
                });
            }
            let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                return Ok(jar);
            };
            current = current
                .join(loc)
                .map_err(|_| Error::format(context, "invalid redirect location"))?;
        }
        Err(Error::format(context, "too many redirects"))
    }
}

fn is_allowed_redirect_url(url: &Url, allow_loopback: bool) -> bool {
    let host = url.host_str().unwrap_or_default();
    if allow_loopback && is_loopback_host(host) && matches!(url.scheme(), "http" | "https") {
        return true;
    }
    url.scheme() == "https" && is_account_cookie_domain(host)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len().saturating_mul(2));
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::cookies::parse_set_cookie;

    #[test]
    fn parses_set_cookie_and_handles_removal() {
        let now = 1_700_000_000;
        let (cookie, remove) = parse_set_cookie(
            "JSESSIONID=abc123; Path=/api; Domain=.battle.net; Secure; HttpOnly; Max-Age=3600",
            "account.battle.net",
            "/",
            now,
        )
        .expect("valid cookie");
        assert!(!remove);
        assert_eq!(cookie.name, "JSESSIONID");
        assert_eq!(cookie.value, "abc123");
        assert_eq!(cookie.domain, ".battle.net");
        assert_eq!(cookie.path, "/api");
        assert!(cookie.secure);
        assert!(cookie.http_only);
        assert_eq!(cookie.expires, Some(now + 3600));

        let (_, expired) =
            parse_set_cookie("JSESSIONID=gone; Max-Age=0", "account.battle.net", "/", now)
                .expect("parse");
        assert!(expired);
    }

    #[test]
    fn resolves_regional_sso_url_from_token_prefix() {
        let us = GameToken::parse("US-0123456789abcdef-1").unwrap();
        let eu = GameToken::parse("EU-0123456789abcdef-1").unwrap();
        let kr = GameToken::parse("KR-0123456789abcdef-1").unwrap();
        let plain = GameToken::parse("0123456789abcdef0123").unwrap();
        assert_eq!(sso_url_for_token(&us), SSO_URL);
        assert_eq!(
            sso_url_for_token(&eu),
            "https://eu.account.battle.net/login/sso"
        );
        assert_eq!(
            sso_url_for_token(&kr),
            "https://kr.account.battle.net/login/sso"
        );
        assert_eq!(sso_url_for_token(&plain), SSO_URL);
    }

    #[test]
    fn percent_encodes_login_authorize_url() {
        assert_eq!(
            percent_encode("https://account.battle.net/oauth2/authorization/account-settings"),
            "https%3A%2F%2Faccount.battle.net%2Foauth2%2Fauthorization%2Faccount-settings"
        );
    }

    #[tokio::test]
    async fn follow_redirects_maps_401_403_to_session_expired_and_keeps_429_503_http() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio::net::TcpListener;

        async fn run_status(status: u16, reason: &'static str) -> Result<Vec<SessionCookie>> {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let task = tokio::spawn(async move {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            });
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .expect("client");
            let account = AccountClient::with_base(client, format!("http://{addr}"));
            let token = GameToken::parse("US-0123456789abcdef-1").unwrap();
            let res = account.open_site_with_sso(&token).await;
            let _ = task.await;
            res
        }

        assert!(matches!(
            run_status(401, "Unauthorized").await,
            Err(Error::SessionExpired)
        ));
        assert!(matches!(
            run_status(403, "Forbidden").await,
            Err(Error::SessionExpired)
        ));
        assert!(matches!(
            run_status(429, "Too Many Requests").await,
            Err(Error::Http {
                status: Some(429),
                ..
            })
        ));
        assert!(matches!(
            run_status(503, "Service Unavailable").await,
            Err(Error::Http {
                status: Some(503),
                ..
            })
        ));
    }
}
