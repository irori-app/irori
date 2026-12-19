//! Async candidate search and resolution across Libretro Thumbnails,
//! LaunchBox, Steam, IGDB, and SteamGridDB.

use std::sync::Arc;

use irori_emulation::EmulationStore;
use irori_extras::igdb::ImageSize;
use irori_extras::libretro_thumbs;
use irori_extras::steamgrid::{self, ApiKey, SgdbGame};
use irori_extras::wiki;
use irori_services::{Backend, SteamAppMetadata};

use super::super::steamgrid::{ArtKind, pick_game};
use super::{Candidate, FetchSource, FetchedArt, ResolvedBundle};

pub(super) fn available_sources_for(
    emulated: bool,
    has_launchbox: bool,
    has_sgdb: bool,
    has_igdb: bool,
) -> Vec<FetchSource> {
    let list: &[(bool, FetchSource)] = if emulated {
        &[
            (true, FetchSource::All),
            (true, FetchSource::Libretro),
            (has_launchbox, FetchSource::LaunchBox),
            (has_sgdb, FetchSource::SteamGridDb),
            (has_igdb, FetchSource::Igdb),
            (true, FetchSource::Steam),
        ]
    } else {
        &[
            (true, FetchSource::All),
            (true, FetchSource::Steam),
            (has_igdb, FetchSource::Igdb),
            (has_sgdb, FetchSource::SteamGridDb),
        ]
    };
    list.iter().filter_map(|&(on, s)| on.then_some(s)).collect()
}

fn libretro_art_slots(hit: &libretro_thumbs::ThumbMatch) -> [Option<FetchedArt>; 6] {
    [
        hit.boxart_url
            .clone()
            .map(|u| FetchedArt::new(u, "Libretro")),
        None,
        None,
        hit.banner_url
            .clone()
            .map(|u| FetchedArt::new(u, "Libretro")),
        hit.logo_url.clone().map(|u| FetchedArt::new(u, "Libretro")),
        None,
    ]
}

fn parse_year(release_date: Option<&str>) -> Option<u32> {
    release_date?.get(..4)?.parse().ok()
}

fn apply_steam_meta(bundle: &mut ResolvedBundle, m: SteamAppMetadata) {
    bundle.year = parse_year(m.release_date.as_deref()).or(bundle.year);
    bundle.developer = m.developer;
    bundle.publisher = m.publisher;
    bundle.genres = m.genres;
    bundle.release_date = m.release_date;
}

fn dot_label(prefix: &str, suffix: Option<&str>) -> String {
    match suffix {
        Some(s) => format!("{prefix} · {s}"),
        None => prefix.to_owned(),
    }
}

fn steam_candidate(app_id: u32, title: String, cover_url: String) -> Candidate {
    Candidate {
        source: FetchSource::Steam,
        title,
        subtitle: Some(format!("Steam #{app_id}")),
        thumb_url: Some(cover_url),
        steam_app_id: Some(app_id),
        ..Default::default()
    }
}

pub(super) fn build_libretro_bundle(
    m: Option<libretro_thumbs::ThumbMatch>,
    fallback_title: String,
    subtitle: Option<String>,
    rom_system: Option<String>,
    sgdb_art: [Option<FetchedArt>; 6],
) -> ResolvedBundle {
    let title = m
        .as_ref()
        .map_or(fallback_title, |x| x.display_title.clone());
    let mut art = m.as_ref().map(libretro_art_slots).unwrap_or_default();
    fill_missing_art(&mut art, sgdb_art);
    ResolvedBundle {
        title,
        rom_system,
        source_label: dot_label("Libretro", subtitle.as_deref()),
        art,
        ..Default::default()
    }
}

pub(super) struct SearchParams {
    pub backend: Backend,
    pub emulation_store: Option<Arc<EmulationStore>>,
    pub query: String,
    pub source: FetchSource,
    pub language: String,
    pub sgdb_key: Option<ApiKey>,
    pub igdb_on: bool,
    pub emulated: bool,
    pub rom_system: Option<String>,
    pub has_launchbox: bool,
    pub linked_app: Option<u32>,
}

pub(super) async fn search_candidates(params: SearchParams) -> anyhow::Result<Vec<Candidate>> {
    let SearchParams {
        backend: b,
        emulation_store,
        query,
        source,
        language,
        sgdb_key,
        igdb_on,
        emulated,
        rom_system,
        has_launchbox,
        linked_app,
    } = params;

    let system_info = rom_system.as_deref().and_then(irori_engines::systems::get);
    let want = |target| source == FetchSource::All || source == target;

    let libretro_fut = async {
        let Some(sys) = system_info
            .filter(|s| emulated && !s.libretro.is_empty() && want(FetchSource::Libretro))
        else {
            return Ok(Vec::new());
        };
        let hits = libretro_thumbs::search(&sys.libretro, &query, 12).await?;
        Ok::<_, anyhow::Error>(
            hits.into_iter()
                .map(|m| {
                    let subtitle = match &m.region {
                        Some(region) => format!("{} · {region}", sys.short),
                        None => sys.name.clone(),
                    };
                    let title = m.display_title.clone();
                    let thumb_url = m.boxart_url.clone().or_else(|| m.banner_url.clone());
                    Candidate {
                        source: FetchSource::Libretro,
                        title,
                        subtitle: Some(subtitle),
                        thumb_url,
                        libretro_match: Some(m),
                        rom_system: Some(sys.id.clone()),
                        ..Default::default()
                    }
                })
                .collect(),
        )
    };

    let launchbox_fut = async {
        let (Some(store), Some(sys_id)) = (
            emulation_store
                .as_ref()
                .filter(|_| emulated && has_launchbox && want(FetchSource::LaunchBox)),
            rom_system.as_deref(),
        ) else {
            return Ok(Vec::new());
        };
        let sys_label = system_info.map_or(sys_id, |s| s.short.as_str());
        let games = store.search_launchbox_system(sys_id, &query).await?;
        Ok::<_, anyhow::Error>(
            games
                .into_iter()
                .take(12)
                .map(|g| {
                    let first_box = g.boxes.first();
                    let thumb_url = first_box.map(irori_extras::launchbox::BoxArt::url);
                    let subtitle =
                        dot_label(sys_label, first_box.and_then(|b| b.region.as_deref()));
                    let title = g.name.clone();
                    Candidate {
                        source: FetchSource::LaunchBox,
                        title,
                        subtitle: Some(subtitle),
                        thumb_url,
                        launchbox_game: Some(g),
                        rom_system: Some(sys_id.to_owned()),
                        ..Default::default()
                    }
                })
                .collect(),
        )
    };

    let steam_fut = async {
        if !want(FetchSource::Steam) {
            return Ok(Vec::new());
        }
        if let Some(id) = query.trim().parse::<u32>().ok().filter(|&n| n > 0) {
            let art = wiki::resolve_steam_artwork_in(u64::from(id), &language).await;
            let title = art.name.unwrap_or_else(|| format!("App {id}"));
            return Ok(vec![steam_candidate(id, title, art.cover_url)]);
        }
        let matches = wiki::search_steam_artwork_in(&query, &language).await?;
        let mut out: Vec<Candidate> = matches
            .into_iter()
            .take(12)
            .filter_map(|m| {
                Some(steam_candidate(
                    u32::try_from(m.app_id).ok()?,
                    m.name,
                    m.cover_url,
                ))
            })
            .collect();
        if let Some(app_id) = linked_app
            && !out.iter().any(|c| c.steam_app_id == Some(app_id))
        {
            let art = wiki::resolve_steam_artwork_in(u64::from(app_id), &language).await;
            let title = art.name.unwrap_or_else(|| query.clone());
            out.insert(0, steam_candidate(app_id, title, art.cover_url));
        }
        Ok::<_, anyhow::Error>(out)
    };

    let igdb_fut = async {
        if !(igdb_on && want(FetchSource::Igdb)) {
            return Ok(Vec::new());
        }
        let games = b.search_igdb(&query).await?;
        Ok::<_, anyhow::Error>(
            games
                .into_iter()
                .take(8)
                .map(|g| {
                    let (title, year) = (g.name.clone(), g.release_year());
                    let subtitle = (!g.developers.is_empty()).then(|| g.developers.join(", "));
                    let thumb_url = g.cover_url(ImageSize::CoverBig);
                    Candidate {
                        source: FetchSource::Igdb,
                        title,
                        year,
                        subtitle,
                        thumb_url,
                        igdb_game: Some(g),
                        ..Default::default()
                    }
                })
                .collect(),
        )
    };

    let sgdb_fut = async {
        let Some(key) = sgdb_key.as_ref().filter(|_| want(FetchSource::SteamGridDb)) else {
            return Ok(Vec::new());
        };
        let games = steamgrid::search_games(key, &query).await?;
        Ok::<_, anyhow::Error>(
            games
                .into_iter()
                .take(8)
                .map(|g| {
                    let year = g.release_year();
                    Candidate {
                        source: FetchSource::SteamGridDb,
                        title: g.name,
                        year,
                        subtitle: Some(format!("SteamGridDB #{}", g.id)),
                        sgdb_id: Some(g.id),
                        ..Default::default()
                    }
                })
                .collect(),
        )
    };

    let (libretro_res, launchbox_res, steam_res, igdb_res, sgdb_res) =
        futures::join!(libretro_fut, launchbox_fut, steam_fut, igdb_fut, sgdb_fut);

    let ordered = if emulated {
        [libretro_res, launchbox_res, sgdb_res, igdb_res, steam_res]
    } else {
        [steam_res, igdb_res, sgdb_res, libretro_res, launchbox_res]
    };

    let mut out = Vec::new();
    let mut first_err = None;
    for res in ordered {
        match res {
            Ok(mut items) => out.append(&mut items),
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    if out.is_empty()
        && let Some(e) = first_err
    {
        return Err(e);
    }
    Ok(out)
}

async fn fetch_sgdb_slots(key: &ApiKey, game_id: u64) -> [Option<FetchedArt>; 6] {
    let (f_cov, f_sq, f_wide, f_bg, f_logo, f_icon) = (
        ArtKind::Cover.filter(),
        ArtKind::Square.filter(),
        ArtKind::Wide.filter(),
        ArtKind::Background.filter(),
        ArtKind::Logo.filter(),
        ArtKind::Icon.filter(),
    );
    let (cover, square, wide, hero, logo, icon) = futures::join!(
        steamgrid::grids(key, game_id, &f_cov),
        steamgrid::grids(key, game_id, &f_sq),
        steamgrid::grids(key, game_id, &f_wide),
        steamgrid::heroes(key, game_id, &f_bg),
        steamgrid::logos(key, game_id, &f_logo),
        steamgrid::icons(key, game_id, &f_icon),
    );
    let pick = |res: anyhow::Result<Vec<steamgrid::SgdbImage>>| {
        res.ok()?
            .into_iter()
            .next()
            .map(|img| FetchedArt::new(img.url, "SGDB"))
    };
    [
        pick(cover),
        pick(square),
        pick(wide),
        pick(hero),
        pick(logo),
        pick(icon),
    ]
}

async fn resolve_sgdb_by_title(key: Option<&ApiKey>, title: &str) -> [Option<FetchedArt>; 6] {
    let Some(key) = key else {
        return Default::default();
    };
    let Ok(games) = steamgrid::search_games(key, title).await else {
        return Default::default();
    };
    let Some(picked): Option<&SgdbGame> = pick_game(&games, title) else {
        return Default::default();
    };
    fetch_sgdb_slots(key, picked.id).await
}

fn fill_missing_art(target: &mut [Option<FetchedArt>; 6], extra: [Option<FetchedArt>; 6]) {
    for (slot, candidate) in target.iter_mut().zip(extra) {
        if slot.is_none() {
            *slot = candidate;
        }
    }
}

pub(super) async fn resolve_candidate(
    b: Backend,
    candidate: Candidate,
    language: String,
    sgdb_key: Option<ApiKey>,
) -> anyhow::Result<ResolvedBundle> {
    match candidate.source {
        FetchSource::Libretro => {
            let m = candidate.libretro_match;
            let title = m
                .as_ref()
                .map_or_else(|| candidate.title.clone(), |x| x.display_title.clone());
            let sgdb_art = resolve_sgdb_by_title(sgdb_key.as_ref(), &title).await;
            Ok(build_libretro_bundle(
                m,
                candidate.title,
                candidate.subtitle,
                candidate.rom_system,
                sgdb_art,
            ))
        }
        FetchSource::LaunchBox => {
            let game = candidate.launchbox_game;
            let title = game
                .as_ref()
                .map_or_else(|| candidate.title.clone(), |g| g.name.clone());
            let cover = game
                .as_ref()
                .and_then(|g| g.boxes.first())
                .map(|box_art| FetchedArt::new(box_art.url(), "LaunchBox"));
            let sys_libretro = candidate
                .rom_system
                .as_deref()
                .and_then(irori_engines::systems::get)
                .map(|s| s.libretro.as_str())
                .filter(|s| !s.is_empty());
            let libretro_fut = async {
                let hit = libretro_thumbs::search(sys_libretro?, &title, 1)
                    .await
                    .ok()?
                    .into_iter()
                    .next()?;
                Some(libretro_art_slots(&hit))
            };
            let (sgdb_art, libretro_art) = futures::join!(
                resolve_sgdb_by_title(sgdb_key.as_ref(), &title),
                libretro_fut
            );
            let mut art: [Option<FetchedArt>; 6] = [cover, None, None, None, None, None];
            fill_missing_art(&mut art, sgdb_art);
            if let Some(lr) = libretro_art {
                fill_missing_art(&mut art, lr);
            }
            Ok(ResolvedBundle {
                title,
                rom_system: candidate.rom_system,
                source_label: dot_label("LaunchBox", candidate.subtitle.as_deref()),
                art,
                ..Default::default()
            })
        }
        FetchSource::Steam | FetchSource::All => {
            let app_id = candidate.steam_app_id.unwrap_or(0);
            let (steam_art, steam_meta, sgdb_art) = futures::join!(
                wiki::resolve_steam_artwork_in(u64::from(app_id), &language),
                b.steam_app_metadata(app_id),
                resolve_sgdb_by_title(sgdb_key.as_ref(), &candidate.title),
            );
            let meta: SteamAppMetadata = steam_meta.ok().flatten().unwrap_or_default();
            let title = if !meta.name.is_empty() {
                meta.name.clone()
            } else {
                steam_art.name.unwrap_or(candidate.title)
            };
            let mut art: [Option<FetchedArt>; 6] = [
                Some(FetchedArt::new(steam_art.cover_url, "Steam")),
                None,
                Some(FetchedArt::new(steam_art.header_url, "Steam")),
                Some(FetchedArt::new(steam_art.hero_url, "Steam")),
                None,
                None,
            ];
            fill_missing_art(&mut art, sgdb_art);
            let mut bundle = ResolvedBundle {
                title,
                steam_app_id: (app_id > 0).then_some(app_id),
                rom_system: candidate.rom_system,
                source_label: format!("Steam #{app_id}"),
                art,
                ..Default::default()
            };
            apply_steam_meta(&mut bundle, meta);
            Ok(bundle)
        }
        FetchSource::Igdb => {
            let g = candidate.igdb_game.unwrap_or_default();
            let sgdb_art = resolve_sgdb_by_title(sgdb_key.as_ref(), &g.name).await;
            let cover = g
                .cover_url(ImageSize::Original)
                .or_else(|| g.cover_url(ImageSize::CoverBig))
                .map(|url| FetchedArt::new(url, "IGDB"));
            let bg = g
                .artworks
                .first()
                .or_else(|| g.screenshots.first())
                .and_then(|id| irori_extras::igdb::image_url(id, ImageSize::HD))
                .map(|url| FetchedArt::new(url, "IGDB"));
            let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, None, None];
            fill_missing_art(&mut art, sgdb_art);
            let join = |list: &[String]| {
                let clean: Vec<&str> = list
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                (!clean.is_empty()).then(|| clean.join(", "))
            };
            Ok(ResolvedBundle {
                title: g.name.clone(),
                year: g.release_year(),
                developer: join(&g.developers),
                publisher: join(&g.publishers),
                genres: g.genres,
                release_date: g.release_date,
                igdb_id: (g.id > 0).then_some(g.id),
                rom_system: candidate.rom_system,
                source_label: format!("IGDB #{}", g.id),
                art,
                ..Default::default()
            })
        }
        FetchSource::SteamGridDb => {
            let gid = candidate.sgdb_id.unwrap_or(0);
            let sgdb_fut = async {
                match sgdb_key.as_ref() {
                    Some(key) if gid > 0 => fetch_sgdb_slots(key, gid).await,
                    _ => Default::default(),
                }
            };
            let steam_fut = async {
                let matches = wiki::search_steam_artwork_in(&candidate.title, &language)
                    .await
                    .unwrap_or_default();
                let wanted = irori_services::search::fold(&candidate.title);
                let hit = matches
                    .into_iter()
                    .find(|m| irori_services::search::fold(&m.name) == wanted)?;
                b.steam_app_metadata(u32::try_from(hit.app_id).ok()?)
                    .await
                    .ok()
                    .flatten()
            };
            let (art, steam_meta) = futures::join!(sgdb_fut, steam_fut);
            let mut bundle = ResolvedBundle {
                title: candidate.title,
                year: candidate.year,
                rom_system: candidate.rom_system,
                source_label: format!("SteamGridDB #{gid}"),
                art,
                ..Default::default()
            };
            if let Some(m) = steam_meta {
                bundle.steam_app_id = Some(m.app_id);
                apply_steam_meta(&mut bundle, m);
            }
            Ok(bundle)
        }
    }
}
