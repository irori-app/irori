//! Async candidate search and resolution across Libretro Thumbnails,
//! LaunchBox (ROM and PC/DOS), Steam, LizardByte GameDB, IGDB, Lutris, and
//! SteamGridDB.

mod supplemental;
use std::sync::Arc;
use supplemental::{vn_candidates, wiki_candidates};

use irori_extras::gamedb::GameDbSearchItem;
use irori_extras::igdb::ImageSize;
use irori_extras::libretro_thumbs;
use irori_extras::steamgrid::{self, ApiKey};
use irori_extras::wiki;
use irori_services::{Backend, SteamAppMetadata};
use irori_ui::store_ports::emulation::EmulationPort;

use super::resolve::resolve_candidate;
use super::{Candidate, FetchSource, FetchedArt, ResolvedBundle};

pub(super) fn available_sources_for(
    emulated: bool,
    has_launchbox: bool,
    has_sgdb: bool,
    has_igdb: bool,
    has_gamedb: bool,
    has_lutris: bool,
) -> Vec<FetchSource> {
    let list: &[(bool, FetchSource)] = if emulated {
        &[
            (true, FetchSource::All),
            (true, FetchSource::Libretro),
            (has_launchbox, FetchSource::LaunchBox),
            (has_gamedb, FetchSource::GameDb),
            (has_sgdb, FetchSource::SteamGridDb),
            (has_igdb, FetchSource::Igdb),
            (has_lutris, FetchSource::Lutris),
            (true, FetchSource::Steam),
        ]
    } else {
        &[
            (true, FetchSource::All),
            (true, FetchSource::Steam),
            (has_gamedb, FetchSource::GameDb),
            (has_igdb, FetchSource::Igdb),
            (has_launchbox, FetchSource::LaunchBox),
            (has_lutris, FetchSource::Lutris),
            (has_sgdb, FetchSource::SteamGridDb),
        ]
    };
    list.iter().filter_map(|&(on, s)| on.then_some(s)).collect()
}

pub(super) fn libretro_art_slots(hit: &libretro_thumbs::ThumbMatch) -> [Option<FetchedArt>; 6] {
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

pub(super) fn parse_year(release_date: Option<&str>) -> Option<u32> {
    release_date?.get(..4)?.parse().ok()
}

pub(super) fn join_non_empty(list: &[String]) -> Option<String> {
    let clean: Vec<&str> = list
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    (!clean.is_empty()).then(|| clean.join(", "))
}

pub(super) fn apply_steam_meta(bundle: &mut ResolvedBundle, m: SteamAppMetadata) {
    bundle.year = parse_year(m.release_date.as_deref()).or(bundle.year);
    bundle.developer = m.developer;
    bundle.publisher = m.publisher;
    bundle.genres = m.genres;
    bundle.release_date = m.release_date;
}

pub(super) fn dot_label(prefix: &str, suffix: Option<&str>) -> String {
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
    pub emulation_store: Option<Arc<dyn EmulationPort>>,
    pub query: String,
    pub source: FetchSource,
    pub language: String,
    pub sgdb_key: Option<ApiKey>,
    pub igdb_on: bool,
    pub gamedb_on: bool,
    pub lutris_on: bool,
    pub emulated: bool,
    pub gamedb_hydrate: usize,
    pub gamedb_limit: usize,
    pub gamedb_stop_after_exact: bool,
    pub rom_system: Option<String>,
    pub has_launchbox: bool,
    pub linked_app: Option<u32>,
}

async fn search_launchbox_candidates(
    b: &Backend,
    emulation_store: Option<&Arc<dyn EmulationPort>>,
    emulated: bool,
    has_launchbox: bool,
    rom_system: Option<&str>,
    sys_label: Option<&str>,
    query: &str,
) -> anyhow::Result<Vec<Candidate>> {
    if !has_launchbox {
        return Ok(Vec::new());
    }
    let (games, label, sys_owned) = if emulated {
        let (Some(store), Some(sys_id)) = (emulation_store, rom_system) else {
            return Ok(Vec::new());
        };
        let list = store.search_launchbox_system(sys_id, query).await?;
        (list, sys_label.unwrap_or(sys_id), Some(sys_id.to_owned()))
    } else {
        (
            b.metadata.search_launchbox_pc(query, 12).await,
            "PC / DOS",
            None,
        )
    };
    Ok(games
        .into_iter()
        .take(12)
        .map(|g| {
            let first_box = g.boxes.first();
            let thumb_url = first_box.map(irori_extras::launchbox::BoxArt::url);
            let subtitle = dot_label(label, first_box.and_then(|b| b.region.as_deref()));
            let title = g.name.clone();
            Candidate {
                source: FetchSource::LaunchBox,
                title,
                subtitle: Some(subtitle),
                thumb_url,
                launchbox_game: Some(g),
                rom_system: sys_owned.clone(),
                ..Default::default()
            }
        })
        .collect())
}

async fn search_steam_candidates(
    query: &str,
    language: &str,
    linked_app: Option<u32>,
) -> anyhow::Result<Vec<Candidate>> {
    if let Some(id) = query.trim().parse::<u32>().ok().filter(|&n| n > 0) {
        let art = wiki::resolve_steam_artwork_in(u64::from(id), language).await;
        let title = art.name.unwrap_or_else(|| format!("App {id}"));
        return Ok(vec![steam_candidate(id, title, art.cover_url)]);
    }
    let matches = wiki::search_steam_artwork_in(query, language).await?;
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
        let art = wiki::resolve_steam_artwork_in(u64::from(app_id), language).await;
        let title = art.name.unwrap_or_else(|| query.to_owned());
        out.insert(0, steam_candidate(app_id, title, art.cover_url));
    }
    Ok(out)
}

pub(crate) struct QuickMatchParams {
    pub backend: Backend,
    pub emulation_store: Option<Arc<dyn EmulationPort>>,
    pub query: String,
    pub language: String,
    pub sgdb_key: Option<ApiKey>,
    pub exe_path: Option<std::path::PathBuf>,
    pub igdb_on: bool,
    pub gamedb_on: bool,
    pub lutris_on: bool,
    pub emulated: bool,
    pub gamedb_limit: usize,
    pub rom_system: Option<String>,
    pub has_launchbox: bool,
}

fn short_source_name(source: FetchSource) -> &'static str {
    match source {
        FetchSource::Libretro => "Libretro",
        FetchSource::LaunchBox => "LaunchBox",
        FetchSource::Steam | FetchSource::All => "Steam",
        FetchSource::GameDb => "GameDB",
        FetchSource::Igdb => "IGDB",
        FetchSource::Lutris => "Lutris",
        FetchSource::SteamGridDb => "SteamGridDB",
        FetchSource::Vndb => "VNDB",
        FetchSource::Wikipedia => "Wikipedia",
    }
}

/// Fill empty fields in `primary` from a secondary exact-title match without
/// overwriting anything the primary source already provided.
pub(crate) fn merge_secondary_bundle(primary: &mut ResolvedBundle, secondary: ResolvedBundle) {
    fill_missing_art(&mut primary.art, secondary.art);
    if primary.year.is_none() {
        primary.year = secondary.year;
    }
    if primary.developer.is_none() {
        primary.developer = secondary.developer;
    }
    if primary.publisher.is_none() {
        primary.publisher = secondary.publisher;
    }
    if primary.genres.is_empty() {
        primary.genres = secondary.genres;
    }
    if primary.release_date.is_none() {
        primary.release_date = secondary.release_date;
    }
    if primary
        .description
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        primary.description = secondary.description;
        primary.wiki_url = secondary.wiki_url;
    }
    if primary.series.is_none() {
        primary.series = secondary.series;
    }
    if primary.themes.is_empty() {
        primary.themes = secondary.themes;
    }
    if primary.screenshots.is_empty() {
        primary.screenshots = secondary.screenshots;
    }
    if primary.steam_app_id.is_none() {
        primary.steam_app_id = secondary.steam_app_id;
    }
    if primary.igdb_id.is_none() {
        primary.igdb_id = secondary.igdb_id;
    }
    if primary.gamedb_id.is_none() {
        primary.gamedb_id = secondary.gamedb_id;
    }
    if primary.launchbox_id.is_none() {
        primary.launchbox_id = secondary.launchbox_id;
    }
    if primary.vndb_id.is_none() {
        primary.vndb_id = secondary.vndb_id;
    }
    if primary.lutris_slug.is_none() {
        primary.lutris_slug = secondary.lutris_slug;
    }
}

/// Resolve the single best candidate silently for the `Add game` match strip,
/// returning both the merged metadata and the full candidate list so clicking
/// `Change` opens `Download metadata` immediately without re-querying.
pub(crate) async fn quick_auto_match(
    params: QuickMatchParams,
) -> Option<(super::FetchedMetadata, Vec<Candidate>)> {
    let b = params.backend.clone();
    let language = params.language.clone();
    let sgdb_key = params.sgdb_key.clone();
    let exe_path = params.exe_path.clone();
    let query = params.query.clone();
    let emulated = params.emulated;
    let candidates = search_candidates(SearchParams {
        backend: params.backend,
        emulation_store: params.emulation_store,
        query: query.clone(),
        source: FetchSource::All,
        language: params.language,
        sgdb_key: params.sgdb_key,
        igdb_on: params.igdb_on,
        gamedb_on: params.gamedb_on,
        lutris_on: params.lutris_on,
        emulated,
        gamedb_hydrate: 2,
        gamedb_limit: params.gamedb_limit,
        gamedb_stop_after_exact: true,
        rom_system: params.rom_system,
        has_launchbox: params.has_launchbox,
        linked_app: None,
    })
    .await
    .ok()?;
    let wanted = irori_services::search::fold(&query);
    let mut exact_matches: Vec<Candidate> = candidates
        .iter()
        .filter(|c| !wanted.is_empty() && irori_services::search::fold(&c.title) == wanted)
        .cloned()
        .collect();
    if exact_matches
        .iter()
        .filter(|c| c.source == FetchSource::Wikipedia)
        .count()
        > 1
    {
        exact_matches.retain(|c| c.source != FetchSource::Wikipedia);
    }
    let vns = exact_matches
        .iter()
        .filter(|c| c.source == FetchSource::Vndb)
        .count();
    if vns > 1 {
        exact_matches.retain(|c| c.source != FetchSource::Vndb);
    }
    let (picked, exact_match, secondary) = if !exact_matches.is_empty() {
        let primary = exact_matches.remove(0);
        let mut seen_sources = vec![primary.source];
        let mut extras = Vec::new();
        for cand in exact_matches {
            if !seen_sources.contains(&cand.source) {
                seen_sources.push(cand.source);
                extras.push(cand);
                if b.settings.app().metadata_order.is_empty() && extras.len() >= 2 {
                    break;
                }
            }
        }
        (primary, true, extras)
    } else {
        (
            candidates
                .iter()
                .find(|c| c.source != FetchSource::Vndb && c.source != FetchSource::Wikipedia)?
                .clone(),
            false,
            Vec::new(),
        )
    };
    let wiki_only = picked.source == FetchSource::Wikipedia;
    let primary_source = short_source_name(picked.source).to_owned();
    let fallback_thumb = picked.thumb_url.clone();
    let mut bundle = Box::pin(resolve_candidate(
        b.clone(),
        picked,
        language.clone(),
        sgdb_key.clone(),
        emulated,
        false,
    ))
    .await
    .ok()?;
    for extra in secondary {
        if let Ok(sec) = Box::pin(resolve_candidate(
            b.clone(),
            extra,
            language.clone(),
            None,
            emulated,
            false,
        ))
        .await
        {
            merge_secondary_bundle(&mut bundle, sec);
        }
    }
    if bundle.art[5].is_none()
        && let Some(exe) =
            exe_path.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        && let Ok(png) = irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
    {
        bundle.art[5] = Some(FetchedArt::new(png.to_string_lossy().into_owned(), ".exe"));
    }
    let thumb_url = bundle.art[0]
        .as_ref()
        .map(|a| a.url.clone())
        .or(fallback_thumb);
    let year = bundle
        .year
        .or_else(|| parse_year(bundle.release_date.as_deref()));
    Some((
        super::FetchedMetadata {
            matched_name: bundle.title.clone(),
            source_label: primary_source,
            year,
            thumb_url,
            exact_match,
            title: (!wiki_only && !bundle.title.is_empty()).then_some(bundle.title),
            developer: bundle.developer,
            publisher: bundle.publisher,
            genres: (!bundle.genres.is_empty()).then_some(bundle.genres),
            release_date: bundle.release_date,
            description: bundle.description,
            series: bundle.series,
            themes: (!bundle.themes.is_empty()).then_some(bundle.themes),
            screenshots: (!bundle.screenshots.is_empty()).then_some(bundle.screenshots),
            steam_app_id: bundle.steam_app_id,
            igdb_id: bundle.igdb_id,
            gamedb_id: bundle.gamedb_id,
            launchbox_id: bundle.launchbox_id,
            lutris_slug: bundle.lutris_slug,
            vndb_id: bundle.vndb_id,
            wiki_url: bundle.wiki_url,
            rom_system: bundle.rom_system,
            art: bundle.art.map(|a| a.map(|x| x.url)),
        },
        candidates,
    ))
}

async fn search_libretro_candidates(
    sys: Option<&irori_engines::System>,
    emulated: bool,
    query: &str,
) -> anyhow::Result<Vec<Candidate>> {
    let Some(sys) = sys.filter(|s| emulated && !s.libretro.is_empty()) else {
        return Ok(Vec::new());
    };
    let hits = libretro_thumbs::search(&sys.libretro, query, 12).await?;
    Ok(hits
        .into_iter()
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
        .collect())
}

async fn search_gamedb_candidates(
    b: &Backend,
    query: &str,
    pc_only: bool,
    hydrate: usize,
    limit: usize,
    stop_after_exact: bool,
) -> anyhow::Result<Vec<Candidate>> {
    let items = b
        .metadata
        .search_gamedb_hybrid(query, pc_only, hydrate, limit, stop_after_exact)
        .await?;
    Ok(items
        .into_iter()
        .take(limit)
        .map(|item| match item {
            GameDbSearchItem::Full(g) => {
                let (id, title, year) = (g.id, g.name.clone(), g.release_year());
                let subtitle = join_non_empty(&g.developers);
                let thumb_url = g.cover_url(ImageSize::CoverBig);
                Candidate {
                    source: FetchSource::GameDb,
                    title,
                    year,
                    subtitle,
                    thumb_url,
                    gamedb_id: Some(id),
                    gamedb_game: Some(*g),
                    ..Default::default()
                }
            }
            GameDbSearchItem::Stub(h) => Candidate {
                source: FetchSource::GameDb,
                title: h.name,
                subtitle: Some(format!("GameDB #{}", h.id)),
                gamedb_id: Some(h.id),
                ..Default::default()
            },
        })
        .collect())
}

async fn search_igdb_candidates(b: &Backend, query: &str) -> anyhow::Result<Vec<Candidate>> {
    let games = b.metadata.search_igdb(query).await?;
    Ok(games
        .into_iter()
        .take(8)
        .map(|g| {
            let (title, year) = (g.name.clone(), g.release_year());
            let subtitle = join_non_empty(&g.developers);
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
        .collect())
}

async fn search_lutris_candidates(b: &Backend, query: &str) -> anyhow::Result<Vec<Candidate>> {
    let games = b.metadata.search_lutris_games(query).await?;
    Ok(games
        .into_iter()
        .take(8)
        .map(|g| {
            let (title, year, thumb_url) = (g.name.clone(), g.year, g.cover_url.clone());
            let subtitle = (!g.genres.is_empty()).then(|| g.genres.join(", "));
            Candidate {
                source: FetchSource::Lutris,
                title,
                year,
                subtitle,
                thumb_url,
                lutris_game: Some(g),
                ..Default::default()
            }
        })
        .collect())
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
        gamedb_on,
        lutris_on,
        emulated,
        gamedb_hydrate,
        gamedb_limit,
        gamedb_stop_after_exact,
        rom_system,
        has_launchbox,
        linked_app,
    } = params;

    let system_info = rom_system.as_deref().and_then(irori_engines::systems::get);
    let want = |target| source == FetchSource::All || source == target;

    let libretro_fut = async {
        if !want(FetchSource::Libretro) {
            return Ok(Vec::new());
        }
        search_libretro_candidates(system_info, emulated, &query).await
    };
    let launchbox_fut = async {
        if !want(FetchSource::LaunchBox) {
            return Ok(Vec::new());
        }
        search_launchbox_candidates(
            &b,
            emulation_store.as_ref(),
            emulated,
            has_launchbox,
            rom_system.as_deref(),
            system_info.map(|s| s.short.as_str()),
            &query,
        )
        .await
    };
    let steam_fut = async {
        if !want(FetchSource::Steam) {
            return Ok(Vec::new());
        }
        search_steam_candidates(&query, &language, linked_app).await
    };
    let gamedb_fut = async {
        if !(gamedb_on && want(FetchSource::GameDb)) {
            return Ok(Vec::new());
        }
        search_gamedb_candidates(
            &b,
            &query,
            !emulated,
            gamedb_hydrate,
            gamedb_limit,
            gamedb_stop_after_exact,
        )
        .await
    };
    let igdb_fut = async {
        if !(igdb_on && want(FetchSource::Igdb)) {
            return Ok(Vec::new());
        }
        search_igdb_candidates(&b, &query).await
    };
    let lutris_fut = async {
        if !(lutris_on && want(FetchSource::Lutris)) {
            return Ok(Vec::new());
        }
        search_lutris_candidates(&b, &query).await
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

    let prefs = b.settings.app();
    let vn = vn_candidates(&b, &query, prefs.vndb && want(FetchSource::Vndb));
    let wiki = wiki_candidates(&b, &query, prefs.wikipedia && want(FetchSource::Wikipedia));
    let (
        vn_res,
        wiki_res,
        libretro_res,
        launchbox_res,
        steam_res,
        gamedb_res,
        igdb_res,
        lutris_res,
        sgdb_res,
    ) = futures::join!(
        vn,
        wiki,
        libretro_fut,
        launchbox_fut,
        steam_fut,
        gamedb_fut,
        igdb_fut,
        lutris_fut,
        sgdb_fut
    );

    let ordered = if emulated {
        [
            libretro_res,
            launchbox_res,
            gamedb_res,
            sgdb_res,
            igdb_res,
            lutris_res,
            steam_res,
        ]
    } else {
        [
            steam_res,
            gamedb_res,
            igdb_res,
            launchbox_res,
            lutris_res,
            sgdb_res,
            libretro_res,
        ]
    };

    let mut out = Vec::new();
    let mut first_err = None;
    for res in ordered.into_iter().chain([vn_res, wiki_res]) {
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
    let folded = irori_services::search::fold(&query);
    out.sort_by_key(|c| {
        (
            irori_services::search::fold(&c.title) != folded,
            prefs
                .metadata_order
                .iter()
                .position(|k| k == c.source.key())
                .unwrap_or(usize::MAX),
        )
    });
    Ok(out)
}

pub(super) fn fill_missing_art(
    target: &mut [Option<FetchedArt>; 6],
    extra: [Option<FetchedArt>; 6],
) {
    for (slot, candidate) in target.iter_mut().zip(extra) {
        if slot.is_none() {
            *slot = candidate;
        }
    }
}
