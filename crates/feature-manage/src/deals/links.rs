//! Opening Deals & Free URLs in the appropriate signed-in surface.
//!
//! - Direct Steam URLs -> `steam://store/<appid>` when Steam is connected, else OS browser.
//! - Epic / GOG / itch.io URLs (including ITAD `itad.link` and CJ affiliate
//!   redirects whose target matches the store) -> Irori's persistent
//!   `store_window`, preserving cookies/login and ITAD tracking parameters while
//!   refreshing the store library on close.
//! - Other partner stores -> OS browser.

use gpui_kit::{App, Window};
use irori_core::Runner;
use irori_extras::discounts::{DealStore, FreeStore};
use irori_ui::backend;

use crate::store_window::open_store_window;

const AFFILIATE_REDIRECT_HOSTS: &[&str] = &[
    "dpbolvw.net",
    "anrdoezrs.net",
    "jdoqocy.com",
    "tkqlhce.com",
    "kqzyfj.com",
];

pub(super) fn open_external_url(url: &str, cx: &mut App) {
    if let Some(valid) = irori_ui::web_url(url) {
        cx.open_url(&valid);
    }
}

pub(super) fn is_direct_host(url: &str, suffix: &str) -> bool {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !host.is_empty() && (host == suffix || host.ends_with(&format!(".{suffix}")))
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_affiliate_redirect_for(url: &str, store_suffix: &str) -> bool {
    if !AFFILIATE_REDIRECT_HOSTS
        .iter()
        .any(|host| is_direct_host(url, host))
    {
        return false;
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    let query = query.split('#').next().unwrap_or(query);
    query.split('&').any(|pair| {
        pair.split_once('=')
            .filter(|(k, _)| k.eq_ignore_ascii_case("url"))
            .is_some_and(|(_, v)| is_direct_host(&percent_decode(v), store_suffix))
    })
}

pub(super) fn is_store_window_url(url: &str, store_suffix: &str) -> bool {
    is_direct_host(url, store_suffix)
        || is_direct_host(url, "itad.link")
        || is_affiliate_redirect_for(url, store_suffix)
}

pub(super) fn open_deal_url(
    store: DealStore,
    url: &str,
    steam_app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(valid) = irori_ui::web_url(url) else {
        return;
    };
    match store {
        DealStore::Steam if is_direct_host(&valid, "steampowered.com") => {
            if let Some(sid) = steam_app_id
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
                && backend(cx)
                    .store(Runner::Steam)
                    .and_then(|s| s.user())
                    .is_some()
            {
                cx.open_url(&format!("steam://store/{sid}"));
                return;
            }
            cx.open_url(&valid);
        }
        DealStore::Gog if is_store_window_url(&valid, "gog.com") => {
            open_store_window(Runner::Gog, Some(valid), window, cx);
        }
        DealStore::Epic if is_store_window_url(&valid, "epicgames.com") => {
            open_store_window(Runner::Legendary, Some(valid), window, cx);
        }
        _ => cx.open_url(&valid),
    }
}

pub(super) fn open_free_url(
    store: FreeStore,
    url: &str,
    steam_app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(valid) = irori_ui::web_url(url) else {
        return;
    };
    match store {
        FreeStore::Epic if is_store_window_url(&valid, "epicgames.com") => {
            open_store_window(Runner::Legendary, Some(valid), window, cx);
        }
        FreeStore::Gog if is_store_window_url(&valid, "gog.com") => {
            open_store_window(Runner::Gog, Some(valid), window, cx);
        }
        FreeStore::Itch if is_store_window_url(&valid, "itch.io") => {
            open_store_window(Runner::Itch, Some(valid), window, cx);
        }
        FreeStore::Steam if is_direct_host(&valid, "steampowered.com") => {
            if let Some(sid) = steam_app_id
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
                && backend(cx)
                    .store(Runner::Steam)
                    .and_then(|s| s.user())
                    .is_some()
            {
                cx.open_url(&format!("steam://store/{sid}"));
                return;
            }
            cx.open_url(&valid);
        }
        _ => cx.open_url(&valid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_direct_itad_and_gog_affiliate_links_to_store_window() {
        assert!(is_store_window_url(
            "https://www.gog.com/en/game/chicken_shoot_xmas_edition",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://itad.link/0195dd24-f5d4-7166-ab95-9dca9d6693c0/?app=e2mfas",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://www.dpbolvw.net/click-6305441-15456889?url=https%3A%2F%2Fwww.gog.com%2Fen%2Fgame%2Fchicken_shoot_xmas_edition",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://itad.link/018d959e-0873-7148-a8f7-ce80c8e18e09/?app=e2mfas",
            "epicgames.com"
        ));
        assert!(!is_store_window_url(
            "https://www.dpbolvw.net/click-6305441-15456889?url=https%3A%2F%2Fevil.example%2Fphish",
            "gog.com"
        ));
        assert!(!is_store_window_url(
            "https://untrusted.example/gog",
            "gog.com"
        ));
    }
}
