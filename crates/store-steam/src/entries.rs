//! Library entries and game details built from what Steam knows: installed
//! apps, the account's games, cached and store art, and store pages.

use std::path::{Path, PathBuf};

use irori_core::age_rating;
use irori_core::util::format_bytes;
use irori_core::{
    AgeRating, ExtraInfo, GameInfo, GameMode, HostPlatform, InstallPlatform, InstalledInfo,
    RatingSystem, Requirement, Runner,
};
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
    cover: String,
    hero: String,
    logo: String,
    header: String,
}

impl Art {
    fn of(id: &str, local: Option<&LocalArt>, remote: Option<&RemoteArt>) -> Self {
        let pick = |cached: Option<&PathBuf>, stored: Option<&String>, fixed: &str| {
            cached
                .map(|p| file_url(p))
                .or_else(|| stored.cloned())
                .unwrap_or_else(|| format!("{STEAM_CDN}/{id}/{fixed}"))
        };
        Self {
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

/// Whether Steam's store metadata (art and supported platforms) has not been
/// fetched for this app yet.
pub(crate) fn needs_remote_assets(remote: Option<&RemoteArt>) -> bool {
    remote.is_none_or(|r| r.platforms.is_none())
}

/// The store art and supported platforms worth keeping from Steam's answer.
pub(crate) fn remote_art(assets: &AppAssets) -> RemoteArt {
    RemoteArt {
        cover: assets.cover_2x.clone().or_else(|| assets.cover.clone()),
        hero: assets.hero_2x.clone().or_else(|| assets.hero.clone()),
        logo: assets.logo_2x.clone().or_else(|| assets.logo.clone()),
        header: assets.header.clone(),
        platforms: Some(assets.platforms),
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
                url: m.stream_url()?,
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
mod tests {
    use super::*;

    #[test]
    fn maps_store_page_categories_to_game_modes() {
        // Portal 2's categories, as its store page lists them.
        let portal2: AppDetails = serde_json::from_value(serde_json::json!({
            "categories": [
                {"id": 2, "description": "Single-player"}, {"id": 1, "description": "Multi-player"},
                {"id": 9, "description": "Co-op"}, {"id": 38, "description": "Online Co-op"},
                {"id": 39, "description": "Shared/Split Screen Co-op"},
                {"id": 24, "description": "Shared/Split Screen"},
                {"id": 22, "description": "Steam Achievements"}, {"id": 23, "description": "Steam Cloud"},
                {"id": 44, "description": "Remote Play Together"}
            ]
        }))
        .unwrap();
        assert_eq!(
            extra_info("620", &portal2).game_modes,
            [
                GameMode::Single,
                GameMode::Coop,
                GameMode::Local,
                GameMode::Online
            ]
        );
        // An older page: "Multi-player" alone is network play.
        assert_eq!(game_modes([2, 1]), [GameMode::Single, GameMode::Online]);
        // Split screen PvP only: no online play is claimed.
        assert_eq!(game_modes([1, 49, 37]), [GameMode::Local]);
        assert_eq!(game_modes([20]), [GameMode::Online, GameMode::Mmo]);
        assert_eq!(game_modes([47, 48]), [GameMode::Coop, GameMode::Online]);
        assert!(game_modes([22, 23, 44]).is_empty());
    }

    #[test]
    fn maps_trailers_with_the_stores_pick_first() {
        let details: AppDetails = serde_json::from_value(serde_json::json!({
            "movies": [
                {"id": 1, "name": "Gameplay ", "mp4": {"480": "https://cdn/g.mp4"}},
                {"id": 2, "name": "Launch", "highlight": true,
                 "thumbnail": "https://cdn/l.jpg", "hls_h264": "https://cdn/l.m3u8"},
                {"id": 3, "name": "Nothing"}
            ]
        }))
        .unwrap();
        let info = extra_info("10", &details);
        let names: Vec<&str> = info.videos.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["Launch", "Gameplay"]);
        assert_eq!(info.videos[0].url, "https://cdn/l.m3u8");
        assert_eq!(
            info.videos[0].thumbnail.as_deref(),
            Some("https://cdn/l.jpg")
        );
        assert_eq!(info.videos[1].thumbnail, None);
    }

    #[test]
    fn maps_store_page_ratings() {
        let details: AppDetails = serde_json::from_value(serde_json::json!({
            "name": "Rated",
            "ratings": {
                "esrb": {"rating": "e10", "descriptors": "Fantasy Violence\r\nMild Blood",
                         "use_age_gate": "true", "required_age": "10"},
                "pegi": {"rating": "7", "descriptors": "Violence"},
                "cero": {"rating": "b"},
                "dejus": {"rating": "l"},
                "oflc": {"rating": "pg"},
                "steam_germany": {"rating_generated": "1", "rating": "6", "required_age": "6",
                                  "banned": "0", "use_age_gate": "0", "descriptors": ""},
                "unknownboard": {"rating": "x"}
            }
        }))
        .unwrap();
        let ratings = age_ratings(&details);
        let titles: Vec<String> = ratings.iter().map(AgeRating::title).collect();
        assert_eq!(
            titles,
            ["CERO B", "ClassInd L", "ESRB E10+", "ACB PG", "PEGI 7"]
        );
        let esrb = &ratings[2];
        assert_eq!(esrb.age, Some(10));
        assert_eq!(esrb.descriptors, ["Fantasy Violence", "Mild Blood"]);
        assert_eq!(extra_info("1", &details).age_ratings, ratings);
        // Pages without ratings have none.
        let bare: AppDetails =
            serde_json::from_value(serde_json::json!({"ratings": null})).unwrap();
        assert!(age_ratings(&bare).is_empty());
    }

    #[test]
    fn art_prefers_the_cache_then_the_store() {
        let local = LocalArt {
            cover: Some(PathBuf::from(
                "/steam/appcache/librarycache/7/a/library_capsule.jpg",
            )),
            ..Default::default()
        };
        let remote = RemoteArt {
            cover: Some("https://store/cover.jpg".into()),
            hero: Some("https://store/hero.jpg".into()),
            ..Default::default()
        };
        let art = Art::of("7", Some(&local), Some(&remote));
        assert_eq!(
            art.cover,
            "file:///steam/appcache/librarycache/7/a/library_capsule.jpg"
        );
        assert_eq!(art.hero, "https://store/hero.jpg");
        assert!(art.logo.ends_with("/7/logo.png"));
        assert!(needs_remote_assets(None));
        assert!(needs_remote_assets(Some(&remote)));
        let with_platforms = RemoteArt {
            platforms: Some(irori_steam_api::Platforms {
                windows: true,
                mac: false,
                linux: false,
            }),
            ..remote
        };
        assert!(!needs_remote_assets(Some(&with_platforms)));
    }

    #[test]
    fn installed_proton_build_reports_windows_on_linux() {
        let proton_app = InstalledApp {
            app_id: "1222140".into(),
            name: "Detroit: Become Human".into(),
            install_path: PathBuf::from("/steam/steamapps/common/Detroit"),
            size_on_disk: 1024,
            build_id: "1".into(),
            last_updated: None,
            manifest: PathBuf::from("/steam/steamapps/appmanifest_1222140.acf"),
            windows_build: true,
            in_bottle: false,
        };
        let info = installed_for(&proton_app, None, None, HostPlatform::Linux);
        assert_eq!(info.installed_platform(), Some(InstallPlatform::Windows));
        assert!(!info.is_linux_native);
        assert_eq!(info.platforms, vec![InstallPlatform::Windows]);

        // Even when the store also ships a Linux build, forcing Proton keeps
        // install.platform == Windows and is_linux_native == false.
        let dual_remote = RemoteArt {
            platforms: Some(irori_steam_api::Platforms {
                windows: true,
                mac: true,
                linux: true,
            }),
            ..Default::default()
        };
        let forced = installed_for(&proton_app, None, Some(&dual_remote), HostPlatform::Linux);
        assert_eq!(forced.installed_platform(), Some(InstallPlatform::Windows));
        assert!(!forced.is_linux_native);
        assert!(forced.is_mac_native);
        assert_eq!(
            forced.platforms,
            vec![
                InstallPlatform::Windows,
                InstallPlatform::Linux,
                InstallPlatform::Mac
            ]
        );

        let native_linux = InstalledApp {
            windows_build: false,
            ..proton_app
        };
        let native = installed_for(&native_linux, None, None, HostPlatform::Linux);
        assert_eq!(native.installed_platform(), Some(InstallPlatform::Linux));
        assert!(native.is_linux_native);
        assert_eq!(native.platforms, vec![InstallPlatform::Linux]);

        let mac = installed_for(&native_linux, None, None, HostPlatform::Mac);
        assert_eq!(mac.installed_platform(), Some(InstallPlatform::Mac));
        assert!(mac.is_mac_native);
        assert_eq!(mac.platforms, vec![InstallPlatform::Mac]);
    }

    #[test]
    fn owned_games_use_cached_store_platforms() {
        let game = LibraryGame {
            app_id: "1222140".into(),
            name: "Detroit: Become Human".into(),
            ..Default::default()
        };
        // Without cached store metadata, do not falsely claim Linux or macOS native.
        let uncached = owned(&game, None, None);
        assert!(uncached.platforms.is_empty());
        assert!(!uncached.is_linux_native);
        assert!(!uncached.is_mac_native);

        let win_only = RemoteArt {
            platforms: Some(irori_steam_api::Platforms {
                windows: true,
                mac: false,
                linux: false,
            }),
            ..Default::default()
        };
        let info = owned(&game, None, Some(&win_only));
        assert_eq!(info.platforms, vec![InstallPlatform::Windows]);
        assert!(!info.is_linux_native);
        assert!(!info.is_mac_native);

        let multi = RemoteArt {
            platforms: Some(irori_steam_api::Platforms {
                windows: true,
                mac: true,
                linux: true,
            }),
            ..Default::default()
        };
        let multi_info = owned(&game, None, Some(&multi));
        assert_eq!(
            multi_info.platforms,
            vec![
                InstallPlatform::Windows,
                InstallPlatform::Linux,
                InstallPlatform::Mac
            ]
        );
        assert!(multi_info.is_linux_native);
        assert!(multi_info.is_mac_native);
    }

    #[test]
    fn same_detects_platform_changes() {
        let app = InstalledApp {
            app_id: "620".into(),
            name: "Portal 2".into(),
            install_path: PathBuf::from("/steam/steamapps/common/Portal 2"),
            size_on_disk: 2048,
            build_id: "7".into(),
            last_updated: None,
            manifest: PathBuf::from("/steam/steamapps/appmanifest_620.acf"),
            windows_build: false,
            in_bottle: false,
        };
        let linux = installed_for(&app, None, None, HostPlatform::Linux);
        assert!(same(&linux, &linux));

        let proton = installed_for(
            &InstalledApp {
                windows_build: true,
                ..app
            },
            None,
            None,
            HostPlatform::Linux,
        );
        assert!(!same(&linux, &proton));

        let game = LibraryGame {
            app_id: "70".into(),
            name: "Half-Life".into(),
            ..Default::default()
        };
        let before = owned(&game, None, None);
        let after = owned(
            &game,
            None,
            Some(&RemoteArt {
                platforms: Some(irori_steam_api::Platforms {
                    windows: true,
                    mac: false,
                    linux: false,
                }),
                ..Default::default()
            }),
        );
        assert!(!same(&before, &after));
    }

    #[test]
    fn owned_games_are_installable_through_steam() {
        let game = LibraryGame {
            app_id: "70".into(),
            name: "Half-Life".into(),
            ..Default::default()
        };
        let info = owned(&game, None, None);
        assert!(!info.is_installed && info.installable);
        assert_eq!(info.runner(), Runner::Steam);
        assert!(
            info.art_wide
                .as_deref()
                .is_some_and(|u| u.ends_with("/70/header.jpg"))
        );
    }

    #[test]
    fn requirements_become_plain_lines() {
        let html = "<strong>Minimum:</strong><br><ul class=\"bb_ul\"><li><strong>OS:</strong> Windows 10<br></li><li><strong>Memory:</strong> 8 GB RAM</li></ul>";
        assert_eq!(plain_text(html), "OS: Windows 10\nMemory: 8 GB RAM");
        assert_eq!(plain_text("A &amp; B"), "A & B");
    }

    #[test]
    fn maps_irori_languages_to_steam_names() {
        assert_eq!(store_language("pt_BR"), "brazilian");
        assert_eq!(store_language("zh_Hans"), "schinese");
        assert_eq!(store_language("en"), "english");
    }
}
