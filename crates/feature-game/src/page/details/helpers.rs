//! Pure formatting, tag filtering, link extraction, and path helpers for the
//! game page's Details and Installation & setup cards.

use irori_core::util::format_bytes;
use irori_core::{GameMode, Runner};
use irori_ui::i18n::t_args;

/// Steam tags shown as chips before the rest wait behind "+N".
pub(super) const TAG_CHIPS: usize = 6;

/// How many of `count` chips to show when at most `max` fit, and how many the
/// "+N" chip stands for. A lone extra shows itself rather than "+1".
pub(super) fn chip_split(count: usize, max: usize) -> (usize, Option<usize>) {
    if count <= max + 1 {
        (count, None)
    } else {
        (max, Some(count - max))
    }
}

/// The Steam tags worth a chip: those that no genre or game mode the page
/// already shows names (in the interface language or as Steam spells the
/// mode in English).
pub(in crate::page) fn tag_chips<S: AsRef<str>>(
    tags: &[S],
    genres: &[String],
    modes: &[GameMode],
) -> Vec<String> {
    use irori_services::search::tag_key;
    let shown: std::collections::HashSet<String> = genres
        .iter()
        .map(|g| tag_key(g))
        .chain(
            modes
                .iter()
                .map(|m| tag_key(&irori_ui::game_mode::label(*m))),
        )
        .collect();
    tags.iter()
        .map(AsRef::as_ref)
        .filter(|tag| !shown.contains(&tag_key(tag)))
        .filter(|tag| {
            GameMode::from_search(tag).is_none_or(|named| !named.iter().all(|m| modes.contains(m)))
        })
        .map(str::to_owned)
        .collect()
}

/// Numeric GOG product id suitable for GOGDB URLs (excludes synthetic entries
/// like `gog-redist`).
pub(in crate::page) fn gog_product_id(id: &irori_core::GameId) -> Option<&str> {
    (id.runner == Runner::Gog
        && !id.app_name.is_empty()
        && id.app_name.chars().all(|c| c.is_ascii_digit()))
    .then_some(id.app_name.as_ref())
}

/// The pages the Links row offers besides the store page and the user's
/// own, as name and address: GOGDB for a GOG game, else SteamDB for a game
/// with a Steam app, then the pages the compatibility sources found.
pub(in crate::page) fn known_links(
    gog_id: Option<&str>,
    steam_app: Option<u32>,
    compat: Option<&crate::hooks::CompatibilityInfo>,
) -> Vec<(String, String)> {
    let mut links = Vec::new();
    if let Some(id) = gog_id.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())) {
        links.push((
            "GOGDB".into(),
            format!("https://www.gogdb.org/product/{id}"),
        ));
    } else if let Some(app) = steam_app {
        links.push(("SteamDB".into(), format!("https://steamdb.info/app/{app}/")));
    }
    let Some(info) = compat else {
        return links;
    };
    if let Some(url) = &info.pcgamingwiki_url {
        links.push(("PCGamingWiki".into(), url.clone()));
    }
    // A search page isn't the game's.
    if let Some(url) = info.protondb_url.as_ref().filter(|u| u.contains("/app/")) {
        links.push(("ProtonDB".into(), url.clone()));
    }
    if let Some(url) = info
        .scores
        .iter()
        .find(|s| s.source == "IGDB")
        .and_then(|s| s.url.clone())
    {
        links.push(("IGDB".into(), url));
    }
    if let Some(url) = info.how_long_to_beat.as_ref().and_then(|h| h.url.clone()) {
        links.push(("HowLongToBeat".into(), url));
    }
    links
}

/// The install's size as the store gives it, else as measured on disk
/// (marked as such), else nothing.
pub(in crate::page) fn install_size_text(
    store_bytes: u64,
    store_text: &str,
    measured: Option<u64>,
) -> String {
    if store_bytes > 0 {
        return format_bytes(store_bytes);
    }
    if !store_text.trim().is_empty() {
        return store_text.to_string();
    }
    match measured.filter(|b| *b > 0) {
        Some(bytes) => t_args(
            "game.details.measured_size",
            &[("size", &format_bytes(bytes))],
        )
        .to_string(),
        None => String::new(),
    }
}

/// Shorten an install path to `…/parent/leaf` for narrow inspector rows.
pub(in crate::page) fn shorten_install_path(path: &std::path::Path) -> String {
    let parts: Vec<_> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy()),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("…/{parent}/{leaf}"),
        _ => path.display().to_string(),
    }
}
