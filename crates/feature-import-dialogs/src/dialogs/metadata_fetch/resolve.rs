//! Candidate detail and artwork resolution for [`super::MetadataFetcher`].

use irori_core::cmd_spec::CancellationToken;
use irori_extras::igdb::ImageSize;
use irori_extras::libretro_thumbs;
use irori_extras::steamgrid::{self, ApiKey, SgdbGame};
use irori_extras::wiki;
use irori_services::{Backend, SteamAppMetadata};

use super::super::steamgrid::{ArtKind, ArtKindExt as _, pick_game};
use super::search::{
    apply_steam_meta, build_libretro_bundle, dot_label, fill_missing_art, join_non_empty,
    libretro_art_slots, merge_secondary_bundle, parse_year,
};
use super::{Candidate, FetchSource, FetchedArt, ResolvedBundle};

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
            .map(|img| FetchedArt::new(img.url, "SteamGridDB"))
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

async fn resolve_launchbox_candidate(
    b: &Backend,
    candidate: Candidate,
    sgdb_key: Option<&ApiKey>,
) -> ResolvedBundle {
    let game = candidate.launchbox_game;
    let db_id = game.as_ref().map(|g| g.id).unwrap_or(0);
    let title = game
        .as_ref()
        .map_or_else(|| candidate.title.clone(), |g| g.name.clone());
    let cover = game
        .as_ref()
        .and_then(|g| g.boxes.first())
        .map(|box_art| FetchedArt::new(box_art.url(), "LaunchBox"));
    let bg = game
        .as_ref()
        .and_then(|g| g.fanart_url())
        .map(|u| FetchedArt::new(u, "LaunchBox"));
    let logo = game
        .as_ref()
        .and_then(|g| g.logo_url())
        .map(|u| FetchedArt::new(u, "LaunchBox"));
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
    let (details, sgdb_art, libretro_art) = futures::join!(
        b.metadata.launchbox_details(db_id),
        resolve_sgdb_by_title(sgdb_key, &title),
        libretro_fut
    );
    let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, logo, None];
    fill_missing_art(&mut art, sgdb_art);
    if let Some(lr) = libretro_art {
        fill_missing_art(&mut art, lr);
    }
    let mut bundle = ResolvedBundle {
        title,
        launchbox_id: (db_id > 0).then_some(db_id),
        rom_system: candidate.rom_system,
        source_label: dot_label("LaunchBox", candidate.subtitle.as_deref()),
        art,
        ..Default::default()
    };
    if let Some(d) = details {
        bundle.screenshots = d.screenshot_urls();
        bundle.year = parse_year(d.release_date.as_deref());
        bundle.description = d.overview;
        bundle.developer = d.developer;
        bundle.publisher = d.publisher;
        bundle.series = d.series;
        bundle.release_date = d.release_date;
        bundle.genres = d.genres;
    }
    bundle
}

pub(super) fn gamedb_to_bundle(
    g: irori_extras::gamedb::GameDbGame,
    rom_system: Option<String>,
) -> ResolvedBundle {
    let cover = g
        .cover_url(ImageSize::CoverBig)
        .map(|u| FetchedArt::new(u, "GameDB"));
    let bg = g.background_url().map(|u| FetchedArt::new(u, "GameDB"));
    let screenshots = g.screenshot_urls();
    ResolvedBundle {
        title: g.name.clone(),
        year: g.release_year(),
        developer: join_non_empty(&g.developers),
        publisher: join_non_empty(&g.publishers),
        genres: g.genres,
        release_date: g.release_date,
        description: g.summary,
        series: g.series,
        themes: g.themes,
        screenshots,
        gamedb_id: (g.id > 0).then_some(g.id),
        rom_system,
        source_label: format!("GameDB #{}", g.id),
        art: [cover, None, None, bg, None, None],
        ..Default::default()
    }
}

async fn enrich_bundle_from_gamedb(b: &Backend, bundle: &mut ResolvedBundle, emulated: bool) {
    if !b.settings.app().gamedb || bundle.title.trim().is_empty() {
        return;
    }
    let Ok(hits) = b
        .metadata
        .search_gamedb_scoped(&bundle.title, !emulated, 3)
        .await
    else {
        return;
    };
    let wanted = irori_services::search::fold(&bundle.title);
    let Some(matched) = hits
        .into_iter()
        .find(|g| irori_services::search::fold(&g.name) == wanted)
    else {
        return;
    };
    merge_secondary_bundle(bundle, gamedb_to_bundle(matched, bundle.rom_system.clone()));
}

async fn enrich_description_from_wikipedia(b: &Backend, bundle: &mut ResolvedBundle) {
    if bundle
        .description
        .as_deref()
        .is_some_and(|d| !d.trim().is_empty())
        || bundle.title.trim().is_empty()
    {
        return;
    }
    let year = bundle
        .year
        .or_else(|| parse_year(bundle.release_date.as_deref()));
    if let Some(summary) = b
        .metadata
        .wikipedia_summary_for_title(&bundle.title, year)
        .await
    {
        bundle.description = Some(summary.description);
        if bundle.year.is_none() {
            bundle.year = summary.year;
        }
        if bundle.release_date.is_none() {
            bundle.release_date = summary.year.map(|y| y.to_string());
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct ExtensionMetadataPatch {
    pub ext_id: String,
    pub summary: Option<String>,
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
}

/// Merge sanitized extension metadata into `bundle`, filling ONLY missing or
/// empty fields and tagging `bundle.source_label` with `patch.ext_id` when at
/// least one field is supplied. Never overwrites existing fields.
pub(super) fn merge_extension_metadata_into_bundle(
    bundle: &mut ResolvedBundle,
    patch: ExtensionMetadataPatch,
) -> bool {
    let mut filled = false;
    if bundle
        .description
        .as_deref()
        .is_none_or(|d| d.trim().is_empty())
        && let Some(summary) = patch
            .summary
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    {
        bundle.description = Some(summary);
        filled = true;
    }
    if bundle
        .developer
        .as_deref()
        .is_none_or(|d| d.trim().is_empty())
        && let Some(dev) = patch
            .developer
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    {
        bundle.developer = Some(dev);
        filled = true;
    }
    if bundle
        .publisher
        .as_deref()
        .is_none_or(|p| p.trim().is_empty())
        && let Some(pub_name) = patch
            .publisher
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    {
        bundle.publisher = Some(pub_name);
        filled = true;
    }
    if bundle.genres.is_empty() && !patch.genres.is_empty() {
        bundle.genres = patch.genres;
        filled = true;
    }
    if bundle.themes.is_empty() && !patch.tags.is_empty() {
        bundle.themes = patch.tags;
        filled = true;
    }
    if bundle
        .release_date
        .as_deref()
        .is_none_or(|r| r.trim().is_empty())
        && let Some(date) = patch
            .release_date
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    {
        if bundle.year.is_none() {
            bundle.year = parse_year(Some(&date));
        }
        bundle.release_date = Some(date);
        filled = true;
    }
    let ext_id = patch.ext_id.trim();
    if filled && !ext_id.is_empty() {
        if bundle.source_label.trim().is_empty() {
            bundle.source_label = ext_id.to_owned();
        } else if !bundle.source_label.contains(ext_id) {
            bundle.source_label.push_str(" + ");
            bundle.source_label.push_str(ext_id);
        }
    }
    filled
}

async fn enrich_bundle_from_extensions(b: &Backend, bundle: &mut ResolvedBundle, emulated: bool) {
    if b.ext_host.is_suppressed() || bundle.title.trim().is_empty() {
        return;
    }
    let runner = if emulated {
        "emulation"
    } else if bundle.steam_app_id.is_some() {
        "steam"
    } else {
        "sideload"
    };
    let app_name = bundle
        .steam_app_id
        .map(|id| id.to_string())
        .unwrap_or_default();
    let year = bundle
        .year
        .or_else(|| parse_year(bundle.release_date.as_deref()));
    let results = b
        .ext_host
        .resolve_metadata_for(
            runner,
            &app_name,
            &bundle.title,
            year,
            CancellationToken::new(),
        )
        .await;
    for res in results {
        merge_extension_metadata_into_bundle(
            bundle,
            ExtensionMetadataPatch {
                ext_id: res.ext_id,
                summary: res.summary,
                genres: res.genres,
                tags: res.tags,
                release_date: res.release_date,
                developer: res.developer,
                publisher: res.publisher,
            },
        );
    }
}

pub(super) async fn resolve_candidate(
    b: Backend,
    candidate: Candidate,
    language: String,
    sgdb_key: Option<ApiKey>,
    emulated: bool,
    allow_enrichment: bool,
) -> anyhow::Result<ResolvedBundle> {
    let source = candidate.source;
    let mut bundle = Box::pin(resolve_candidate_primary(
        &b,
        candidate,
        &language,
        sgdb_key.as_ref(),
    ))
    .await?;
    if !allow_enrichment {
        return Ok(bundle);
    }
    let sparse_details = bundle.developer.is_none()
        || bundle.publisher.is_none()
        || bundle
            .description
            .as_deref()
            .is_none_or(|d| d.trim().is_empty());
    if sparse_details
        && matches!(
            source,
            FetchSource::Libretro | FetchSource::SteamGridDb | FetchSource::Lutris
        )
    {
        Box::pin(enrich_bundle_from_gamedb(&b, &mut bundle, emulated)).await;
    }
    if source != FetchSource::Vndb && source != FetchSource::Wikipedia {
        Box::pin(enrich_description_from_wikipedia(&b, &mut bundle)).await;
    }
    Box::pin(enrich_bundle_from_extensions(&b, &mut bundle, emulated)).await;
    Ok(bundle)
}

async fn resolve_lutris_candidate(
    b: &Backend,
    candidate: Candidate,
    sgdb_key: Option<&ApiKey>,
) -> ResolvedBundle {
    let stub = candidate.lutris_game.unwrap_or_default();
    let detail_fut = async {
        if stub.slug.is_empty() {
            None
        } else {
            b.metadata
                .lutris_game_by_slug(&stub.slug)
                .await
                .ok()
                .flatten()
        }
    };
    let (full, sgdb_art) = futures::join!(detail_fut, resolve_sgdb_by_title(sgdb_key, &stub.name));
    let g = match full {
        Some(mut d) => {
            if d.name.trim().is_empty() {
                d.name = stub.name;
            }
            if d.slug.trim().is_empty() {
                d.slug = stub.slug;
            }
            d.year = d.year.or(stub.year);
            d.cover_url = d.cover_url.or(stub.cover_url);
            d.background_url = d.background_url.or(stub.background_url);
            if d.genres.is_empty() {
                d.genres = stub.genres;
            }
            d.description = d.description.or(stub.description);
            d
        }
        None => stub,
    };
    let cover = g.cover_url.map(|u| FetchedArt::new(u, "Lutris"));
    let bg = g.background_url.map(|u| FetchedArt::new(u, "Lutris"));
    let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, None, None];
    fill_missing_art(&mut art, sgdb_art);
    let slug = (!g.slug.is_empty()).then(|| g.slug.clone());
    ResolvedBundle {
        title: g.name,
        year: g.year,
        genres: g.genres,
        release_date: g.year.map(|y| y.to_string()),
        description: g.description,
        lutris_slug: slug,
        rom_system: candidate.rom_system,
        source_label: "Lutris".into(),
        art,
        ..Default::default()
    }
}

async fn resolve_candidate_primary(
    b: &Backend,
    candidate: Candidate,
    language: &str,
    sgdb_key: Option<&ApiKey>,
) -> anyhow::Result<ResolvedBundle> {
    match candidate.source {
        FetchSource::Vndb | FetchSource::Wikipedia => candidate
            .ready
            .map(|x| *x)
            .ok_or_else(|| anyhow::anyhow!("Missing metadata")),
        FetchSource::Libretro => {
            let m = candidate.libretro_match;
            let title = m
                .as_ref()
                .map_or_else(|| candidate.title.clone(), |x| x.display_title.clone());
            let sgdb_art = resolve_sgdb_by_title(sgdb_key, &title).await;
            Ok(build_libretro_bundle(
                m,
                candidate.title,
                candidate.subtitle,
                candidate.rom_system,
                sgdb_art,
            ))
        }
        FetchSource::LaunchBox => Ok(resolve_launchbox_candidate(b, candidate, sgdb_key).await),
        FetchSource::Steam | FetchSource::All => {
            let app_id = candidate.steam_app_id.unwrap_or(0);
            let (steam_art, steam_meta, sgdb_art) = futures::join!(
                wiki::resolve_steam_artwork_in(u64::from(app_id), language),
                b.metadata.steam_app_metadata(app_id),
                resolve_sgdb_by_title(sgdb_key, &candidate.title),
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
                steam_art.logo_url.map(|u| FetchedArt::new(u, "Steam")),
                steam_art.icon_url.map(|u| FetchedArt::new(u, "Steam")),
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
        FetchSource::GameDb => {
            let g = match candidate.gamedb_game {
                Some(g) => g,
                None => match candidate.gamedb_id {
                    Some(id) => b
                        .metadata
                        .gamedb_game_by_id(id)
                        .await
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                    None => Default::default(),
                },
            };
            let lookup_title = if g.name.is_empty() {
                &candidate.title
            } else {
                &g.name
            };
            let sgdb_art = resolve_sgdb_by_title(sgdb_key, lookup_title).await;
            let mut bundle = gamedb_to_bundle(g, candidate.rom_system);
            if bundle.title.is_empty() {
                bundle.title = candidate.title;
            }
            fill_missing_art(&mut bundle.art, sgdb_art);
            Ok(bundle)
        }
        FetchSource::Igdb => {
            let g = candidate.igdb_game.unwrap_or_default();
            let sgdb_art = resolve_sgdb_by_title(sgdb_key, &g.name).await;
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
            let screenshots = g
                .screenshots
                .iter()
                .filter_map(|id| irori_extras::igdb::image_url(id, ImageSize::HD))
                .collect();
            let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, None, None];
            fill_missing_art(&mut art, sgdb_art);
            Ok(ResolvedBundle {
                title: g.name.clone(),
                year: g.release_year(),
                developer: join_non_empty(&g.developers),
                publisher: join_non_empty(&g.publishers),
                genres: g.genres,
                release_date: g.release_date,
                description: g.summary,
                series: g.series,
                themes: g.themes,
                screenshots,
                igdb_id: (g.id > 0).then_some(g.id),
                rom_system: candidate.rom_system,
                source_label: format!("IGDB #{}", g.id),
                art,
                ..Default::default()
            })
        }
        FetchSource::Lutris => Ok(resolve_lutris_candidate(b, candidate, sgdb_key).await),
        FetchSource::SteamGridDb => {
            let gid = candidate.sgdb_id.unwrap_or(0);
            let sgdb_fut = async {
                match sgdb_key {
                    Some(key) if gid > 0 => fetch_sgdb_slots(key, gid).await,
                    _ => Default::default(),
                }
            };
            let steam_fut = async {
                let matches = wiki::search_steam_artwork_in(&candidate.title, language)
                    .await
                    .unwrap_or_default();
                let wanted = irori_services::search::fold(&candidate.title);
                let hit = matches
                    .into_iter()
                    .find(|m| irori_services::search::fold(&m.name) == wanted)?;
                b.metadata
                    .steam_app_metadata(u32::try_from(hit.app_id).ok()?)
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

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod tests;
