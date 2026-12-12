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
    if emulated {
        let mut options = vec![FetchSource::All, FetchSource::Libretro];
        if has_launchbox {
            options.push(FetchSource::LaunchBox);
        }
        if has_sgdb {
            options.push(FetchSource::SteamGridDb);
        }
        if has_igdb {
            options.push(FetchSource::Igdb);
        }
        options.push(FetchSource::Steam);
        options
    } else {
        let mut options = vec![FetchSource::All, FetchSource::Steam];
        if has_igdb {
            options.push(FetchSource::Igdb);
        }
        if has_sgdb {
            options.push(FetchSource::SteamGridDb);
        }
        options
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
    let cover = m
        .as_ref()
        .and_then(|x| x.boxart_url.clone())
        .map(|url| FetchedArt {
            url,
            source: "Libretro",
        });
    let bg = m
        .as_ref()
        .and_then(|x| x.banner_url.clone())
        .map(|url| FetchedArt {
            url,
            source: "Libretro",
        });
    let logo = m
        .as_ref()
        .and_then(|x| x.logo_url.clone())
        .map(|url| FetchedArt {
            url,
            source: "Libretro",
        });
    let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, logo, None];
    fill_missing_art(&mut art, sgdb_art);
    let source_label = match subtitle {
        Some(sub) => format!("Libretro · {sub}"),
        None => "Libretro".to_owned(),
    };
    ResolvedBundle {
        title,
        year: None,
        developer: None,
        publisher: None,
        genres: Vec::new(),
        release_date: None,
        steam_app_id: None,
        igdb_id: None,
        rom_system,
        source_label,
        art,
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

    let want_libretro = emulated
        && system_info.is_some_and(|s| !s.libretro.is_empty())
        && matches!(source, FetchSource::All | FetchSource::Libretro);
    let want_launchbox = emulated
        && has_launchbox
        && rom_system.is_some()
        && emulation_store.is_some()
        && matches!(source, FetchSource::All | FetchSource::LaunchBox);
    let want_steam = matches!(source, FetchSource::All | FetchSource::Steam);
    let want_igdb = igdb_on && matches!(source, FetchSource::All | FetchSource::Igdb);
    let want_sgdb =
        sgdb_key.is_some() && matches!(source, FetchSource::All | FetchSource::SteamGridDb);

    let libretro_fut = async {
        if !want_libretro {
            return Ok(Vec::new());
        }
        let Some(sys) = system_info else {
            return Ok(Vec::new());
        };
        let hits = libretro_thumbs::search(&sys.libretro, &query, 12).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
            hits.into_iter()
                .map(|m| {
                    let subtitle = match &m.region {
                        Some(region) => format!("{} · {region}", sys.short),
                        None => sys.name.clone(),
                    };
                    let thumb_url = m.boxart_url.clone().or_else(|| m.banner_url.clone());
                    Candidate {
                        source: FetchSource::Libretro,
                        title: m.display_title.clone(),
                        year: None,
                        subtitle: Some(subtitle),
                        thumb_url,
                        steam_app_id: None,
                        igdb_game: None,
                        sgdb_id: None,
                        libretro_match: Some(m),
                        launchbox_game: None,
                        rom_system: Some(sys.id.clone()),
                    }
                })
                .collect(),
        )
    };

    let launchbox_fut = async {
        if !want_launchbox {
            return Ok(Vec::new());
        }
        let (Some(store), Some(sys_id)) = (emulation_store.as_ref(), rom_system.as_deref()) else {
            return Ok(Vec::new());
        };
        let sys_label = system_info.map_or(sys_id, |s| s.short.as_str());
        let games = store.search_launchbox_system(sys_id, &query).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
            games
                .into_iter()
                .take(12)
                .map(|g| {
                    let first_box = g.boxes.first();
                    let thumb_url = first_box.map(irori_extras::launchbox::BoxArt::url);
                    let subtitle = match first_box.and_then(|b| b.region.as_deref()) {
                        Some(region) => format!("{sys_label} · {region}"),
                        None => sys_label.to_owned(),
                    };
                    Candidate {
                        source: FetchSource::LaunchBox,
                        title: g.name.clone(),
                        year: None,
                        subtitle: Some(subtitle),
                        thumb_url,
                        steam_app_id: None,
                        igdb_game: None,
                        sgdb_id: None,
                        libretro_match: None,
                        launchbox_game: Some(g),
                        rom_system: Some(sys_id.to_owned()),
                    }
                })
                .collect(),
        )
    };

    let steam_fut = async {
        if !want_steam {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        if let Some(id) = query.trim().parse::<u32>().ok().filter(|&n| n > 0) {
            let art = wiki::resolve_steam_artwork_in(u64::from(id), &language).await;
            let title = art.name.unwrap_or_else(|| format!("App {id}"));
            out.push(Candidate {
                source: FetchSource::Steam,
                title,
                year: None,
                subtitle: Some(format!("Steam #{id}")),
                thumb_url: Some(art.cover_url),
                steam_app_id: Some(id),
                igdb_game: None,
                sgdb_id: None,
                libretro_match: None,
                launchbox_game: None,
                rom_system: None,
            });
            return Ok(out);
        }
        let matches = wiki::search_steam_artwork_in(&query, &language).await?;
        for m in matches.into_iter().take(12) {
            if let Ok(app_id) = u32::try_from(m.app_id) {
                out.push(Candidate {
                    source: FetchSource::Steam,
                    title: m.name,
                    year: None,
                    subtitle: Some(format!("Steam #{app_id}")),
                    thumb_url: Some(m.cover_url),
                    steam_app_id: Some(app_id),
                    igdb_game: None,
                    sgdb_id: None,
                    libretro_match: None,
                    launchbox_game: None,
                    rom_system: None,
                });
            }
        }
        if let Some(app_id) = linked_app
            && !out.iter().any(|c| c.steam_app_id == Some(app_id))
        {
            let art = wiki::resolve_steam_artwork_in(u64::from(app_id), &language).await;
            let title = art.name.unwrap_or_else(|| query.clone());
            out.insert(
                0,
                Candidate {
                    source: FetchSource::Steam,
                    title,
                    year: None,
                    subtitle: Some(format!("Steam #{app_id}")),
                    thumb_url: Some(art.cover_url),
                    steam_app_id: Some(app_id),
                    igdb_game: None,
                    sgdb_id: None,
                    libretro_match: None,
                    launchbox_game: None,
                    rom_system: None,
                },
            );
        }
        Ok::<Vec<Candidate>, anyhow::Error>(out)
    };

    let igdb_fut = async {
        if !want_igdb {
            return Ok(Vec::new());
        }
        let games = b.search_igdb(&query).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
            games
                .into_iter()
                .take(8)
                .map(|g| {
                    let subtitle = (!g.developers.is_empty()).then(|| g.developers.join(", "));
                    let thumb = g.cover_url(ImageSize::CoverBig);
                    let year = g.release_year();
                    let title = g.name.clone();
                    Candidate {
                        source: FetchSource::Igdb,
                        title,
                        year,
                        subtitle,
                        thumb_url: thumb,
                        steam_app_id: None,
                        igdb_game: Some(g),
                        sgdb_id: None,
                        libretro_match: None,
                        launchbox_game: None,
                        rom_system: None,
                    }
                })
                .collect(),
        )
    };

    let sgdb_fut = async {
        if !want_sgdb {
            return Ok(Vec::new());
        }
        let Some(key) = sgdb_key.as_ref() else {
            return Ok(Vec::new());
        };
        let games = steamgrid::search_games(key, &query).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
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
                        thumb_url: None,
                        steam_app_id: None,
                        igdb_game: None,
                        sgdb_id: Some(g.id),
                        libretro_match: None,
                        launchbox_game: None,
                        rom_system: None,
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
                if first_err.is_none() {
                    first_err = Some(e);
                }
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
    let f_cover = ArtKind::Cover.filter();
    let f_square = ArtKind::Square.filter();
    let f_wide = ArtKind::Wide.filter();
    let f_bg = ArtKind::Background.filter();
    let f_logo = ArtKind::Logo.filter();
    let f_icon = ArtKind::Icon.filter();

    let (cover, square, wide, hero, logo, icon) = futures::join!(
        steamgrid::grids(key, game_id, &f_cover),
        steamgrid::grids(key, game_id, &f_square),
        steamgrid::grids(key, game_id, &f_wide),
        steamgrid::heroes(key, game_id, &f_bg),
        steamgrid::logos(key, game_id, &f_logo),
        steamgrid::icons(key, game_id, &f_icon),
    );
    let pick = |res: anyhow::Result<Vec<steamgrid::SgdbImage>>| {
        res.ok()
            .and_then(|v| v.into_iter().next())
            .map(|img| FetchedArt {
                url: img.url,
                source: "SGDB",
            })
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
                .map(|box_art| FetchedArt {
                    url: box_art.url(),
                    source: "LaunchBox",
                });
            let sys_libretro = candidate
                .rom_system
                .as_deref()
                .and_then(irori_engines::systems::get)
                .map(|s| s.libretro.as_str())
                .filter(|s| !s.is_empty());
            let libretro_fut = async {
                let Some(lr_sys) = sys_libretro else {
                    return Default::default();
                };
                let Ok(hits) = libretro_thumbs::search(lr_sys, &title, 1).await else {
                    return Default::default();
                };
                let Some(hit) = hits.into_iter().next() else {
                    return Default::default();
                };
                [
                    hit.boxart_url.map(|url| FetchedArt {
                        url,
                        source: "Libretro",
                    }),
                    None,
                    None,
                    hit.banner_url.map(|url| FetchedArt {
                        url,
                        source: "Libretro",
                    }),
                    hit.logo_url.map(|url| FetchedArt {
                        url,
                        source: "Libretro",
                    }),
                    None,
                ]
            };
            let (sgdb_art, libretro_art) = futures::join!(
                resolve_sgdb_by_title(sgdb_key.as_ref(), &title),
                libretro_fut
            );
            let mut art: [Option<FetchedArt>; 6] = [cover, None, None, None, None, None];
            fill_missing_art(&mut art, sgdb_art);
            fill_missing_art(&mut art, libretro_art);
            let source_label = match candidate.subtitle {
                Some(sub) => format!("LaunchBox · {sub}"),
                None => "LaunchBox".to_owned(),
            };
            Ok(ResolvedBundle {
                title,
                year: None,
                developer: None,
                publisher: None,
                genres: Vec::new(),
                release_date: None,
                steam_app_id: None,
                igdb_id: None,
                rom_system: candidate.rom_system,
                source_label,
                art,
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
                meta.name
            } else {
                steam_art.name.unwrap_or(candidate.title)
            };
            let year = meta
                .release_date
                .as_deref()
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok());
            let mut art: [Option<FetchedArt>; 6] = [
                Some(FetchedArt {
                    url: steam_art.cover_url,
                    source: "Steam",
                }),
                None,
                Some(FetchedArt {
                    url: steam_art.header_url,
                    source: "Steam",
                }),
                Some(FetchedArt {
                    url: steam_art.hero_url,
                    source: "Steam",
                }),
                None,
                None,
            ];
            fill_missing_art(&mut art, sgdb_art);
            Ok(ResolvedBundle {
                title,
                year,
                developer: meta.developer,
                publisher: meta.publisher,
                genres: meta.genres,
                release_date: meta.release_date,
                steam_app_id: (app_id > 0).then_some(app_id),
                igdb_id: None,
                rom_system: candidate.rom_system,
                source_label: format!("Steam #{app_id}"),
                art,
            })
        }
        FetchSource::Igdb => {
            let g = candidate.igdb_game.unwrap_or_default();
            let sgdb_art = resolve_sgdb_by_title(sgdb_key.as_ref(), &g.name).await;
            let cover = g
                .cover_url(ImageSize::Original)
                .or_else(|| g.cover_url(ImageSize::CoverBig))
                .map(|url| FetchedArt {
                    url,
                    source: "IGDB",
                });
            let bg = g
                .artworks
                .first()
                .or_else(|| g.screenshots.first())
                .and_then(|id| irori_extras::igdb::image_url(id, ImageSize::HD))
                .map(|url| FetchedArt {
                    url,
                    source: "IGDB",
                });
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
                steam_app_id: None,
                igdb_id: (g.id > 0).then_some(g.id),
                rom_system: candidate.rom_system,
                source_label: format!("IGDB #{}", g.id),
                art,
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
                let app_id = u32::try_from(hit.app_id).ok()?;
                b.steam_app_metadata(app_id).await.ok().flatten()
            };
            let (art, steam_meta) = futures::join!(sgdb_fut, steam_fut);
            let (developer, publisher, genres, release_date, steam_app_id, year) = match steam_meta
            {
                Some(m) => {
                    let y = m
                        .release_date
                        .as_deref()
                        .and_then(|d| d.get(..4))
                        .and_then(|s| s.parse().ok())
                        .or(candidate.year);
                    (
                        m.developer,
                        m.publisher,
                        m.genres,
                        m.release_date,
                        Some(m.app_id),
                        y,
                    )
                }
                None => (None, None, Vec::new(), None, None, candidate.year),
            };
            Ok(ResolvedBundle {
                title: candidate.title,
                year,
                developer,
                publisher,
                genres,
                release_date,
                steam_app_id,
                igdb_id: None,
                rom_system: candidate.rom_system,
                source_label: format!("SteamGridDB #{gid}"),
                art,
            })
        }
    }
}
