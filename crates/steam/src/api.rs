//! [`Client`]: the HTTP transport shared by the web session renewal and
//! library calls.
//!
//! Access tokens and Web API keys travel in query strings or cookies, so every
//! transport error is stripped of its URL before it can reach a message or a
//! log.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::de::DeserializeOwned;

use crate::error::SteamError;

/// Steam's Web API server.
pub const API_BASE: &str = "https://api.steampowered.com";

/// Steam's store server (app details and web login).
pub const STORE_BASE: &str = "https://store.steampowered.com";

/// Steam's web login and JWT refresh server.
pub const LOGIN_BASE: &str = "https://login.steampowered.com";

/// Steam's CDN for store art (`IStoreBrowseService` asset paths are
/// relative to it). Uses `shared.steamstatic.com` directly to avoid the
/// permanent 301 redirect on the legacy `shared.cloudflare.steamstatic.com` host.
pub const ASSETS_BASE: &str = "https://shared.steamstatic.com/store_item_assets";

/// Server base addresses (overridable for tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The Web API, `https://api.steampowered.com`.
    pub api: String,
    /// The store, `https://store.steampowered.com`.
    pub store: String,
    /// The web login server, `https://login.steampowered.com`.
    pub login: String,
    /// The store art CDN, [`ASSETS_BASE`].
    pub assets: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api: API_BASE.into(),
            store: STORE_BASE.into(),
            login: LOGIN_BASE.into(),
            assets: ASSETS_BASE.into(),
        }
    }
}

/// A Steam HTTP client. Holds no credentials: every call takes the auth it
/// needs. Cheap to clone; underlying `reqwest::Client` instances are built
/// lazily on first network use.
#[derive(Debug, Clone)]
pub struct Client {
    endpoints: Endpoints,
}

fn get_or_try_init_client<'a>(
    cell: &'a OnceLock<reqwest::Client>,
    init_lock: &Mutex<()>,
    build: impl FnOnce() -> reqwest::Result<reqwest::Client>,
) -> Result<&'a reqwest::Client> {
    if let Some(client) = cell.get() {
        return Ok(client);
    }
    let _guard = init_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(client) = cell.get() {
        return Ok(client);
    }
    let client = build().context("Could not set up the connection to Steam")?;
    Ok(cell.get_or_init(|| client))
}

impl Client {
    /// A client for Steam's own servers.
    pub fn new() -> Result<Self> {
        Self::with_endpoints(Endpoints::default())
    }

    /// A client for other servers (a test server).
    pub fn with_endpoints(endpoints: Endpoints) -> Result<Self> {
        Ok(Self {
            endpoints: Endpoints {
                api: endpoints.api.trim_end_matches('/').to_string(),
                store: endpoints.store.trim_end_matches('/').to_string(),
                login: endpoints.login.trim_end_matches('/').to_string(),
                assets: endpoints.assets.trim_end_matches('/').to_string(),
            },
        })
    }

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    pub(crate) fn http(&self) -> Result<&'static reqwest::Client> {
        static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
        static INIT: Mutex<()> = Mutex::new(());
        get_or_try_init_client(&HTTP, &INIT, || {
            reqwest::Client::builder()
                .user_agent(concat!("Irori/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(60))
                .build()
        })
    }

    pub(crate) fn no_redirect_http(&self) -> Result<&'static reqwest::Client> {
        static NO_REDIRECT: OnceLock<reqwest::Client> = OnceLock::new();
        static INIT: Mutex<()> = Mutex::new(());
        get_or_try_init_client(&NO_REDIRECT, &INIT, || {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
        })
    }

    /// GET a JSON document; `what` names it in error messages.
    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        url: String,
        query: &[(&str, String)],
        what: &str,
    ) -> Result<T> {
        self.get_json_allowing(url, query, what, &[])
            .await?
            .with_context(|| format!("Steam sent no answer for {what}"))
    }

    /// [`Self::get_json`], with `None` for an HTTP status in `absent`: the
    /// ones Steam answers when there is nothing to send.
    pub(crate) async fn get_json_allowing<T: DeserializeOwned>(
        &self,
        url: String,
        query: &[(&str, String)],
        what: &str,
        absent: &[u16],
    ) -> Result<Option<T>> {
        let resp = self
            .http()?
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Steam")?;
        let status = resp.status();
        if absent.contains(&status.as_u16()) {
            return Ok(None);
        }
        if !status.is_success() {
            if let Some(e) = SteamError::from_http_status(status.as_u16()) {
                return Err(e.into());
            }
            bail!(
                "Steam answered with HTTP status {} for {what}.",
                status.as_u16()
            );
        }
        let body = resp
            .bytes()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Steam's answer was cut off")?;
        serde_json::from_slice(&body)
            .map(Some)
            .with_context(|| format!("Steam sent an unexpected answer for {what}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_endpoint_slashes() {
        let c = Client::with_endpoints(Endpoints {
            api: "http://a/".into(),
            store: "http://s//".into(),
            login: "http://l/".into(),
            assets: "http://c/".into(),
        })
        .unwrap();
        assert_eq!(c.endpoints().api, "http://a");
        assert_eq!(c.endpoints().store, "http://s");
        assert_eq!(c.endpoints().login, "http://l");
        assert_eq!(c.endpoints().assets, "http://c");
        assert_eq!(Endpoints::default().api, API_BASE);
        assert_eq!(Endpoints::default().login, LOGIN_BASE);
    }
}
