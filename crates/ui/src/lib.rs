//! Irori's shared UI layer. Feature crates depend on this crate for backend
//! access ([`state`]), observable models ([`mod@models`]), navigation ([`nav`]),
//! game art ([`art`]), theming ([`theme`]), motion ([`motion`]), desktop
//! notifications ([`system_notify`]) and domain components.

pub mod age_rating;
pub mod ambient_media;
pub mod app_update;
pub mod appearance;
pub mod art;
pub mod art_picker;
pub mod aurelia_auth_problem;
pub mod categories;
pub mod components;
pub mod controller_hint;
pub mod controller_ui;
pub mod copies;
mod cosmic;
pub mod dates;
pub mod deals_steam_hooks;
pub mod default_prefix_switch;
mod desktop_accent;
mod desktop_theme;
mod engine_problem;
pub mod exe_picker;
pub mod file_picker;
pub mod fix;
pub mod format;
pub mod game_log;
pub mod game_mode;
pub mod game_window;
pub mod gamepad;
pub mod glass;
pub mod hidden_lock;
pub mod hooks;
pub mod i18n;
pub mod import_dialogs;
pub mod journal;
mod kde;
mod launcher_problem;
pub mod library_folders;
pub mod log_viewer;
pub mod lutris_summary;
pub mod manage_common;
pub mod media_picker;
mod missing_files;
pub mod models;
pub mod nav;
mod omarchy;
pub mod perf;
pub mod play_status;
pub mod prefix_backup;
pub mod rich_text;
mod rosetta_problem;
mod sandbox_problem;
pub mod save_backups;
pub mod save_backups_menu;
pub mod save_conflict;
pub mod settings_transfer;
pub mod settings_widgets;
pub mod sign_in_helper;
pub mod state;
pub mod steam_switch_problem;
pub mod store_cards;
pub mod store_ports;
pub mod style;
pub mod surface;
pub mod system_notify;
mod text_scale;
pub mod theme;
pub mod toast;
pub mod tour;
pub mod trailer;
pub mod user_actions;
mod wallpaper;
pub mod wine_choice;
pub mod wine_installs;
mod xbox_problem;

pub use irori_ui_kit::{focus_zones, middle_scroll, motion, popovers, tooltip};
pub use models::{Models, models};
pub use nav::{Route, navigate};
pub use state::{BackendTask, backend, run};
pub use theme::UiColors;

/// `url` when it is a web address. Links from stores and community data go
/// through this: the system opens anything else (`file:`, a network share, a
/// custom scheme) with whatever handles it. Steam's `linkfilter` redirector
/// (`steamcommunity.com/linkfilter/?u=...`) is unwrapped to its validated
/// `http(s)` target so clicks land directly on the destination page.
pub fn web_url(url: &str) -> Option<String> {
    let trimmed = validate_http_url(url)?;
    if let Some(unwrapped) = unwrap_steam_linkfilter(trimmed) {
        return Some(unwrapped);
    }
    Some(trimmed.to_string())
}

/// Short, human-readable destination for tooltips (scheme and leading `www.`
/// stripped, capped to keep tooltips compact).
pub fn web_url_display(url: &str) -> Option<String> {
    let clean = web_url(url)?;
    let (_, rest) = clean.split_once("://")?;
    let rest = rest
        .strip_prefix("www.")
        .or_else(|| rest.strip_prefix("WWW."))
        .unwrap_or(rest)
        .trim_end_matches('/');
    if rest.is_empty() {
        return None;
    }
    const MAX_CHARS: usize = 64;
    let mut chars = rest.chars();
    let prefix: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        Some(format!("{prefix}…"))
    } else {
        Some(prefix)
    }
}

fn validate_http_url(url: &str) -> Option<&str> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!authority.is_empty()).then_some(url)
}

fn unwrap_steam_linkfilter(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let (host, after_host) = rest.split_once('/')?;
    if !host.eq_ignore_ascii_case("steamcommunity.com") {
        return None;
    }
    let (path, query_and_frag) = after_host.split_once('?')?;
    let path = path.trim_end_matches('/');
    if !path.eq_ignore_ascii_case("linkfilter") {
        return None;
    }
    let query = query_and_frag.split('#').next().unwrap_or("");
    for pair in query.split('&') {
        let Some((key, raw_val)) = pair.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case("u") || key.eq_ignore_ascii_case("url") {
            let decoded = percent_decode_utf8(raw_val)?;
            let valid = validate_http_url(&decoded)?;
            if valid.chars().any(|c| c.is_control() || c.is_whitespace()) {
                continue;
            }
            // Guard against recursive linkfilter chains pointing back to linkfilter.
            let is_nested_linkfilter = valid
                .split_once("://")
                .and_then(|(_, r)| r.split_once('/'))
                .is_some_and(|(h, p)| {
                    h.eq_ignore_ascii_case("steamcommunity.com")
                        && p.split('?')
                            .next()
                            .unwrap_or("")
                            .trim_end_matches('/')
                            .eq_ignore_ascii_case("linkfilter")
                });
            if !is_nested_linkfilter {
                return Some(valid.to_string());
            }
        }
    }
    None
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hi = (*bytes.get(i + 1)? as char).to_digit(16)?;
                let lo = (*bytes.get(i + 2)? as char).to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

use gpui_kit::App;
use irori_services::Backend;

/// Install backend access, models, navigation, art and themes. Call after
/// `gpui_kit::init` and before opening windows.
pub fn init(backend: Backend, cx: &mut App) {
    i18n::register(i18n::CATALOGS);
    i18n::set_language(&backend.settings.app().ui_language);
    state::AppState::install(backend, cx);
    theme::install(cx);
    theme::follow_desktop(cx);
    theme::follow_text_scale(cx);
    art::install(cx);
    surface::install(cx);
    rich_text::install(cx);
    focus_zones::install(cx);
    nav::install(cx);
    models::install(cx);
    controller_hint::install(cx);
    theme::follow_wallpaper(cx);
    appearance::follow(cx);
}

#[cfg(test)]
mod tests {
    use super::{web_url, web_url_display};

    #[test]
    fn web_url_accepts_http_and_https_and_rejects_other_schemes() {
        assert_eq!(
            web_url("https://www.dota2.com/cosmicchaos").as_deref(),
            Some("https://www.dota2.com/cosmicchaos")
        );
        assert_eq!(
            web_url("  http://example.com/news  ").as_deref(),
            Some("http://example.com/news")
        );
        assert_eq!(web_url("javascript:alert(1)"), None);
        assert_eq!(web_url("file:///etc/passwd"), None);
        assert_eq!(web_url("steam://run/570"), None);
        assert_eq!(web_url("https://"), None);
    }

    #[test]
    fn web_url_unwraps_steam_linkfilter_to_validated_http_target() {
        assert_eq!(
            web_url(
                "https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fwww.dota2.com%2Fcosmicchaos"
            )
            .as_deref(),
            Some("https://www.dota2.com/cosmicchaos")
        );
        assert_eq!(
            web_url("https://steamcommunity.com/linkfilter/?l=english&url=https%3A%2F%2Fcrimsondesert.pearlabyss.com%2Fsupport")
                .as_deref(),
            Some("https://crimsondesert.pearlabyss.com/support")
        );
        // Unsafe inner targets must never be returned; fall back to the Steam URL.
        assert_eq!(
            web_url("https://steamcommunity.com/linkfilter/?u=javascript%3Aalert(1)").as_deref(),
            Some("https://steamcommunity.com/linkfilter/?u=javascript%3Aalert(1)")
        );
        assert_eq!(
            web_url("https://steamcommunity.com/linkfilter/?u=file%3A%2F%2F%2Fetc%2Fpasswd")
                .as_deref(),
            Some("https://steamcommunity.com/linkfilter/?u=file%3A%2F%2F%2Fetc%2Fpasswd")
        );
        // Nested linkfilter does not unwrap into another linkfilter.
        let nested = "https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fsteamcommunity.com%2Flinkfilter%2F%3Fu%3Dhttps%253A%252F%252Fexample.com";
        assert_eq!(web_url(nested).as_deref(), Some(nested));
    }

    #[test]
    fn web_url_display_strips_scheme_www_and_linkfilter() {
        assert_eq!(
            web_url_display("https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fwww.dota2.com%2Fcosmicchaos%2F")
                .as_deref(),
            Some("dota2.com/cosmicchaos")
        );
        assert_eq!(
            web_url_display("https://www.eurogamer.net/gta-6-sales").as_deref(),
            Some("eurogamer.net/gta-6-sales")
        );
        assert_eq!(web_url_display("javascript:void(0)"), None);
    }
}
