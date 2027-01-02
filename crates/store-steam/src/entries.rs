//! Library entries and game details built from what Steam knows: installed
//! apps, the account's games, cached and store art, and store pages.

use std::path::{Path, PathBuf};

use irori_core::{
    AgeRating, ExtraInfo, GameInfo, GameMode, HostPlatform, InstallPlatform, InstalledInfo,
    RatingSystem, Requirement, Runner,
};
use irori_core::{age_rating, util::format_bytes};
use irori_steam_api::{AppAssets, AppDetails};

use crate::account::{LibraryGame, RemoteArt};
use crate::scan::{InstalledApp, LocalArt};

/// Fixed art addresses. Only older apps have their art there: newer ones
/// keep it under hashed addresses that Steam's cache or store name.
pub(crate) const STEAM_CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";

/// A local file as art URL.
fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// The four images of an app: Steam's cache first, then the store's
/// addresses, then the fixed ones.
struct Art {
    icon: Option<String>,
    cover: String,
    hero: String,
    logo: String,
    header: String,
}

/// Whether a local Steam `librarycache` file is already a high-res `2x` variant.
fn is_hires_local(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.contains("_2x."))
}

/// Whether a Steam CDN asset URL carries a `_2x` asset (ignoring query strings
/// and Steam's legacy fallback where `header_2x` points at 1x `header.jpg`).
fn is_real_2x_url(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url);
    path.contains("_2x.")
}

/// Whether a remote Steam CDN URL is higher-resolution than a `1x` local cache
/// file (`library_hero.jpg` 1920x620, `library_capsule.jpg` 300x450,
/// `library_header.jpg`/`header.jpg` 460x215).
fn is_hires_remote(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url);
    path.contains("_2x.") || path.contains("capsule_616x353")
}

impl Art {
    fn of(id: &str, local: Option<&LocalArt>, remote: Option<&RemoteArt>) -> Self {
        let pick = |cached: Option<&PathBuf>, stored: Option<&String>, fixed: &str| {
            // Prefer local Steam cache when it is already 2x or when remote
            // offers no higher-resolution upgrade (zero network). When Steam
            // only cached a 1x file locally (e.g. 1920x620 hero or 460x215
            // header) and the store API provides a 2x / 616x353 asset, prefer
            // the higher-resolution CDN URL (cached once on disk by ArtStore).
            if let Some(p) = cached
                && (is_hires_local(p) || !stored.is_some_and(|u| is_hires_remote(u)))
            {
                return file_url(p);
            }
            stored
                .cloned()
                .or_else(|| cached.map(|p| file_url(p)))
                .unwrap_or_else(|| format!("{STEAM_CDN}/{id}/{fixed}"))
        };
        Self {
            icon: local.and_then(|a| a.icon.as_ref()).map(|p| file_url(p)),
            cover: pick(
                local.and_then(|a| a.cover.as_ref()),
                remote.and_then(|a| a.cover.as_ref()),
                "library_600x900_2x.jpg",
            ),
            hero: pick(
                local.and_then(|a| a.hero.as_ref()),
                remote.and_then(|a| a.hero.as_ref()),
                "library_hero.jpg",
            ),
            logo: pick(
                local.and_then(|a| a.logo.as_ref()),
                remote.and_then(|a| a.logo.as_ref()),
                "logo.png",
            ),
            header: pick(
                local.and_then(|a| a.header.as_ref()),
                remote.and_then(|a| a.header.as_ref()),
                "header.jpg",
            ),
        }
    }
}

/// Whether Steam's store metadata (high-res art and supported platforms) has
/// not been fetched or upgraded for this app yet.
pub(crate) fn needs_remote_assets(remote: Option<&RemoteArt>) -> bool {
    remote.is_none_or(|r| r.platforms.is_none() || !r.hires_checked)
}

/// App IDs missing high-resolution remote art, installed games first so visible
/// Home/Library tiles upgrade in the very first `store_assets` batch.
pub(crate) fn missing_remote_art(
    games: &[std::sync::Arc<GameInfo>],
    remote: &std::collections::HashMap<String, RemoteArt>,
) -> Vec<String> {
    let mut missing: Vec<&std::sync::Arc<GameInfo>> = games
        .iter()
        .filter(|g| needs_remote_assets(remote.get(&g.app_name)))
        .collect();
    missing.sort_by_key(|g| !g.is_installed);
    missing.into_iter().map(|g| g.app_name.clone()).collect()
}

/// Fetch `IStoreBrowseService` store assets in up to 4 concurrent 100-app batches.
pub(crate) async fn fetch_store_assets(
    client: &irori_steam_api::Client,
    missing: &[u32],
    language: &str,
) -> anyhow::Result<std::collections::HashMap<u32, AppAssets>> {
    let batches: Vec<&[u32]> = missing.chunks(100).collect();
    let mut found = std::collections::HashMap::with_capacity(missing.len());
    for group in batches.chunks(4) {
        let futs = group
            .iter()
            .map(|chunk| client.store_assets(chunk, language, "US"));
        for res in futures::future::join_all(futs).await {
            found.extend(res?);
        }
    }
    Ok(found)
}

/// The store art and supported platforms worth keeping from Steam's answer.
pub(crate) fn remote_art(assets: &AppAssets) -> RemoteArt {
    let real_2x = |opt: &Option<String>| opt.as_ref().filter(|u| is_real_2x_url(u)).cloned();
    // Wide tiles (16:9 in Big Picture, banners on Desktop) look sharpest with
    // `main_capsule_2x` (1232x706, 1.75:1), then real `header_2x` (920x430),
    // then `main_capsule` (616x353, 1.75:1), falling back to `header` (460x215).
    let header = real_2x(&assets.main_capsule_2x)
        .or_else(|| real_2x(&assets.header_2x))
        .or_else(|| assets.main_capsule.clone())
        .or_else(|| assets.header.clone());
    RemoteArt {
        cover: real_2x(&assets.cover_2x).or_else(|| assets.cover.clone()),
        hero: real_2x(&assets.hero_2x).or_else(|| assets.hero.clone()),
        logo: real_2x(&assets.logo_2x).or_else(|| assets.logo.clone()),
        header,
        platforms: Some(assets.platforms),
        hires_checked: true,
    }
}

fn store_platforms(remote: Option<&RemoteArt>) -> Option<irori_steam_api::Platforms> {
    remote.and_then(|r| r.platforms).filter(|p| p.any())
}

fn platforms_list(p: irori_steam_api::Platforms) -> Vec<InstallPlatform> {
    let mut out = Vec::with_capacity(3);
    if p.windows {
        out.push(InstallPlatform::Windows);
    }
    if p.linux {
        out.push(InstallPlatform::Linux);
    }
    if p.mac {
        out.push(InstallPlatform::Mac);
    }
    out
}

fn base(id: &str, title: &str, art: Art) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Steam),
        app_name: id.to_string(),
        title: title.to_string(),
        store_url: Some(format!("https://store.steampowered.com/app/{id}/")),
        art_icon: art.icon,
        art_cover: Some(art.cover),
        art_square: Some(art.header.clone()),
        art_wide: Some(art.header),
        art_background: Some(art.hero),
        art_logo: Some(art.logo),
        can_run_offline: true,
        ..Default::default()
    }
}

/// Library entry of an installed Steam app.
pub(crate) fn installed(
    app: &InstalledApp,
    local: Option<&LocalArt>,
    remote: Option<&RemoteArt>,
) -> GameInfo {
    installed_for(app, local, remote, HostPlatform::current())
}

fn installed_for(
    app: &InstalledApp,
    local: Option<&LocalArt>,
    remote: Option<&RemoteArt>,
    host: HostPlatform,
) -> GameInfo {
    let native = host.native();
    let installed_platform =
        if app.in_bottle || (native == InstallPlatform::Linux && app.windows_build) {
            InstallPlatform::Windows
        } else {
            native
        };
    let store = store_platforms(remote);
    let mut platforms = if app.in_bottle {
        vec![InstallPlatform::Windows]
    } else {
        store.map(platforms_list).unwrap_or_default()
    };
    if !platforms.contains(&installed_platform) {
        platforms.push(installed_platform);
    }
    // On Linux, a build Steam runs through Proton is a Windows build even when
    // the store also ships a native Linux version (e.g. user forced Proton):
    // ReShade, OptiScaler and platform labels all inspect this build.
    let is_linux_native = !app.in_bottle
        && if native == InstallPlatform::Linux {
            !app.windows_build
        } else {
            store.is_some_and(|p| p.linux)
        };
    let is_mac_native = !app.in_bottle
        && if native == InstallPlatform::Mac {
            true
        } else {
            store.is_some_and(|p| p.mac)
        };
    let base = base(&app.app_id, &app.name, Art::of(&app.app_id, local, remote));
    GameInfo {
        is_linux_native,
        is_mac_native,
        platforms,
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: app.install_path.to_string_lossy().into_owned(),
            install_size: format_bytes(app.size_on_disk),
            install_size_bytes: app.size_on_disk,
            version: app.build_id.clone(),
            platform: installed_platform,
            ..Default::default()
        }),
        installable: false,
        ..base
    }
    .finalize()
}

/// Library entry of a game the account owns, or its family shares, that
/// isn't installed. "Install" hands it to Steam.
pub(crate) fn owned(
    game: &LibraryGame,
    local: Option<&LocalArt>,
    remote: Option<&RemoteArt>,
) -> GameInfo {
    let store = store_platforms(remote);
    GameInfo {
        is_linux_native: store.is_some_and(|p| p.linux),
        is_mac_native: store.is_some_and(|p| p.mac),
        platforms: store.map(platforms_list).unwrap_or_default(),
        installable: true,
        has_workshop: game.has_workshop,
        ..base(
            &game.app_id,
            &game.name,
            Art::of(&game.app_id, local, remote),
        )
    }
    .finalize()
}

/// Whether two entries show the same thing.
pub(crate) fn same(a: &GameInfo, b: &GameInfo) -> bool {
    a.app_name == b.app_name
        && a.title == b.title
        && a.is_installed == b.is_installed
        && a.is_linux_native == b.is_linux_native
        && a.is_mac_native == b.is_mac_native
        && a.platforms == b.platforms
        && a.store_hidden == b.store_hidden
        && a.date_added == b.date_added
        && a.last_activity == b.last_activity
        && a.has_workshop == b.has_workshop
        && a.art_icon == b.art_icon
        && a.has_vac == b.has_vac
        && (
            &a.art_cover,
            &a.art_background,
            &a.art_logo,
            &a.art_square,
            &a.art_wide,
        ) == (
            &b.art_cover,
            &b.art_background,
            &b.art_logo,
            &b.art_square,
            &b.art_wide,
        )
        && a.install.as_ref().map(|i| {
            (
                &i.install_path,
                &i.version,
                i.install_size_bytes,
                i.platform,
            )
        }) == b.install.as_ref().map(|i| {
            (
                &i.install_path,
                &i.version,
                i.install_size_bytes,
                i.platform,
            )
        })
}

/// Steam's name for the store language matching Irori's `uiLanguage`.
pub(crate) fn store_language(ui_language: &str) -> &'static str {
    match ui_language {
        "cs" => "czech",
        "de" => "german",
        "es" => "spanish",
        "fr" => "french",
        "it" => "italian",
        "nl" => "dutch",
        "pl" => "polish",
        "pt" => "portuguese",
        "pt_BR" => "brazilian",
        "ro" => "romanian",
        "sv" => "swedish",
        "tr" => "turkish",
        "ru" => "russian",
        "uk" => "ukrainian",
        "ja" => "japanese",
        "ko" => "koreana",
        "zh_Hans" => "schinese",
        "zh_Hant" => "tchinese",
        _ => "english",
    }
}

/// The game page's details from the store page.
pub(crate) fn extra_info(id: &str, details: &AppDetails) -> ExtraInfo {
    let host = HostPlatform::current().native();
    let mut systems = vec![
        (
            InstallPlatform::Windows,
            "Windows",
            &details.pc_requirements,
        ),
        (InstallPlatform::Linux, "Linux", &details.linux_requirements),
        (InstallPlatform::Mac, "macOS", &details.mac_requirements),
    ];
    // This computer's system first.
    irori_core::util::sort_by_key(&mut systems, |(platform, _, _)| *platform != host);
    let requirements = systems
        .into_iter()
        .filter(|(_, _, r)| r.minimum.is_some() || r.recommended.is_some())
        .map(|(_, title, r)| Requirement {
            title: title.to_string(),
            minimum: r.minimum.as_deref().map(plain_text).unwrap_or_default(),
            recommended: r.recommended.as_deref().map(plain_text).unwrap_or_default(),
        })
        .collect();
    let nonempty = |s: &str| (!s.trim().is_empty()).then(|| s.to_string());
    let score = metacritic(details);
    let scores = irori_core::ReviewScores {
        metacritic: score.as_ref().map(|s| s.score),
        ..Default::default()
    };
    let mut supported_platforms = Vec::new();
    if details.platforms.windows {
        supported_platforms.push(InstallPlatform::Windows);
    }
    if details.platforms.mac {
        supported_platforms.push(InstallPlatform::Mac);
    }
    if details.platforms.linux {
        supported_platforms.push(InstallPlatform::Linux);
    }
    ExtraInfo {
        description: nonempty(details.description()),
        short_description: nonempty(&details.short_description),
        requirements,
        release_date: nonempty(&details.release_date.date),
        store_url: Some(format!("https://store.steampowered.com/app/{id}/")),
        changelog: None,
        genres: details
            .genres
            .iter()
            .map(|g| g.description.clone())
            .filter(|g| !g.is_empty())
            .collect(),
        screenshots: details
            .screenshots
            .iter()
            .map(|s| s.path_full.clone())
            .filter(|p| !p.is_empty())
            .collect(),
        videos: videos(&details.movies),
        age_ratings: age_ratings(details),
        game_modes: game_modes(details.categories.iter().map(|c| c.id)),
        developers: Vec::new(),
        has_workshop: details
            .categories
            .iter()
            .any(|c| c.id == crate::aurelia::ops::STEAM_WORKSHOP_CATEGORY_ID),
        has_vac: details
            .categories
            .iter()
            .any(|c| c.id == crate::aurelia::ops::STEAM_VAC_CATEGORY_ID),
        details_from: None,
        score,
        scores,
        controller_support: details
            .controller_support
            .as_deref()
            .and_then(irori_core::ControllerSupport::from_steam),
        supported_platforms,
        ..ExtraInfo::default()
    }
}

/// The Metacritic score the store page shows.
pub(crate) fn metacritic(details: &AppDetails) -> Option<irori_core::CriticScore> {
    let score = details.metacritic.as_ref()?.score;
    irori_core::CriticScore::new("Metacritic", f64::from(score))
}

/// The store page's trailers that have something to play, the store's
/// picks first.
pub(crate) fn videos(movies: &[irori_steam_api::library::Movie]) -> Vec<irori_core::Video> {
    let mut found: Vec<(bool, irori_core::Video)> = movies
        .iter()
        .filter_map(|m| {
            let video = irori_core::Video {
                name: m.name.trim().to_string(),
                thumbnail: m.thumbnail_url(),
                url: m.hd_stream_url()?,
            };
            Some((m.highlight, video))
        })
        .collect();
    irori_core::util::sort_by_key(&mut found, |(highlight, _)| !highlight);
    found.into_iter().map(|(_, v)| v).collect()
}

/// Game modes from the store page's categories. Steam marks the venue
/// (online, LAN, shared or split screen) and the kind (PvP, co-op)
/// separately; "Multi-player" and "PvP" alone, without a venue, are taken
/// as network play, which they are on the pages that predate the venues.
/// LAN play counts as online: both are network multiplayer.
pub(crate) fn game_modes(categories: impl IntoIterator<Item = u64>) -> Vec<GameMode> {
    let mut modes = Vec::new();
    let mut unplaced = false;
    for id in categories {
        match id {
            2 => modes.push(GameMode::Single),
            // Multi-player, PvP.
            1 | 49 => unplaced = true,
            // Online PvP, LAN PvP.
            36 | 47 => modes.push(GameMode::Online),
            // Shared/split screen PvP, shared/split screen.
            37 | 24 => modes.push(GameMode::Local),
            9 => modes.push(GameMode::Coop),
            // Online co-op, LAN co-op.
            38 | 48 => modes.extend([GameMode::Coop, GameMode::Online]),
            // Shared/split screen co-op.
            39 => modes.extend([GameMode::Coop, GameMode::Local]),
            20 => modes.extend([GameMode::Mmo, GameMode::Online]),
            _ => {}
        }
    }
    if unplaced
        && !modes
            .iter()
            .any(|m| matches!(m, GameMode::Local | GameMode::Online))
    {
        modes.push(GameMode::Online);
    }
    irori_core::game_mode::normalized(modes)
}

/// The store page's ratings by board. Steam's `steam_germany` entry
/// repeats the USK's verdict for Germany's store and is left out, as are
/// boards Irori doesn't know.
pub(crate) fn age_ratings(details: &AppDetails) -> Vec<AgeRating> {
    details
        .ratings
        .iter()
        .filter_map(|(board, r)| {
            let system = RatingSystem::from_key(board)?;
            let age = u8::try_from(r.required_age).ok().filter(|a| *a > 0);
            AgeRating::new(
                system,
                &r.rating,
                age_rating::split_descriptors(&r.descriptors, false),
                age,
            )
        })
        .collect()
}

/// Text of Steam's requirement HTML, one item per line, with the
/// "Minimum:" heading Steam repeats in every block left out.
fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name = tag
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "li" | "p" | "ul") && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| !matches!(*l, "Minimum:" | "Recommended:"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests;
