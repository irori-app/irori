//! Extension artwork lookup and multi-source search fan-out helpers for
//! [`super::ArtPicker`].

use gpui_kit::SharedString;
use irori_core::cmd_spec::CancellationToken;
use irori_extras::steamgrid::{self, ApiKey, SgdbImage};
use irori_extras::wiki::{self, SteamArtMatch};
use irori_services::Backend;
use irori_services::screenscraper::RomMedia as _;
use irori_ui::store_ports::emulation::{EmulationPort, LaunchBoxGame};

use super::records::{resolve_lutris_record, resolve_steam_record};
use super::{
    ArtAnimationFilter, ArtKind, ArtSource, Found, MAX_IMAGES, fetch_sgdb_images, gamedb_images,
    igdb_images, launchbox_images, lutris_images, pick_game, pick_record, steam_images, wrap_found,
};

pub(in super::super) type ExtArtTuple = (String, String, String, Option<u32>, Option<u32>);

pub(super) fn media_kind(kind: ArtKind) -> &'static str {
    match kind {
        ArtKind::Cover => "cover",
        ArtKind::Logo => "logo",
        ArtKind::Background => "background",
        _ => "",
    }
}

fn art_kind_slot(kind: ArtKind) -> &'static str {
    match kind {
        ArtKind::Cover => "cover",
        ArtKind::Square => "square",
        ArtKind::Wide => "wide",
        ArtKind::Background => "background",
        ArtKind::Logo => "logo",
        ArtKind::Icon => "icon",
    }
}

pub(in super::super) fn extension_hits_to_found(
    kind: ArtKind,
    hits: Vec<ExtArtTuple>,
) -> (Vec<Found>, Vec<SharedString>) {
    let want = art_kind_slot(kind);
    let mut out = (Vec::new(), Vec::new());
    for (ix, (ext_id, slot, url, width, height)) in hits.into_iter().enumerate() {
        if slot == want && !url.trim().is_empty() {
            let id = 0x1000_0000_u64.saturating_add(ix as u64);
            let thumb = url.clone();
            let image = SgdbImage {
                id,
                url,
                thumb,
                width,
                height,
                mime: None,
            };
            out.0.push(Found {
                source: ArtSource::Web,
                image,
            });
            out.1.push(ext_id.into());
        }
    }
    out
}

pub(super) async fn fetch_extension_art(
    b: &Backend,
    runner: &str,
    app: &str,
    query: &str,
    kind: ArtKind,
    cancel: CancellationToken,
) -> (Vec<Found>, Vec<SharedString>) {
    let (slot, off) = (Some(art_kind_slot(kind)), b.working_offline());
    let hits = b
        .ext_host
        .search_artwork_for(runner, app, query, slot, off, cancel)
        .await;
    let list = hits
        .into_iter()
        .map(|h| (h.ext_id, h.slot, h.url, h.width, h.height))
        .collect();
    extension_hits_to_found(kind, list)
}

pub(super) async fn merged_steam(
    steam_on: bool,
    linked: Option<u64>,
    query: &str,
    language: &str,
    kind: ArtKind,
) -> anyhow::Result<Option<(String, Vec<Found>, Vec<SharedString>)>> {
    if !steam_on {
        return anyhow::Ok(None);
    }
    let record = if let Some(app_id) = linked {
        SteamArtMatch::from_app(app_id, query.to_owned())
    } else {
        let matches = wiki::search_steam_artwork_in(query, language).await?;
        let Some(rec) = pick_record(&matches, query, |m| &m.name).cloned() else {
            return anyhow::Ok(None);
        };
        rec
    };
    let record = resolve_steam_record(record, language).await;
    let found = wrap_found(ArtSource::Steam, steam_images(kind, &record), None);
    Ok(Some((record.name, found, Vec::new())))
}

pub(super) type AllSourceResult = anyhow::Result<Option<(String, Vec<Found>, Vec<SharedString>)>>;

pub(super) struct SearchAllParams {
    pub b: Backend,
    pub query: String,
    pub kind: ArtKind,
    pub anim_filter: ArtAnimationFilter,
    pub key: Option<ApiKey>,
    pub steam_on: bool,
    pub gamedb_on: bool,
    pub igdb_on: bool,
    pub lutris_on: bool,
    pub launchbox_pc: bool,
    pub launchbox: Option<(String, std::sync::Arc<dyn EmulationPort>)>,
    pub own: Option<LaunchBoxGame>,
    pub rom: Option<String>,
    pub language: String,
    pub linked: Option<u64>,
    pub ext_cancel: CancellationToken,
    pub ext_ctx: (&'static str, String),
}

pub(super) async fn stream_all_sources(
    p: SearchAllParams,
    tx: futures::channel::mpsc::UnboundedSender<AllSourceResult>,
) -> anyhow::Result<()> {
    let SearchAllParams {
        b,
        query,
        kind,
        anim_filter,
        key,
        steam_on,
        gamedb_on,
        igdb_on,
        lutris_on,
        launchbox_pc,
        launchbox,
        own,
        rom,
        language,
        linked,
        ext_cancel,
        ext_ctx,
    } = p;
    let steam = merged_steam(steam_on, linked, &query, &language, kind);
    let sgdb = async {
        let Some(key) = key else {
            return anyhow::Ok(None);
        };
        let games = steamgrid::search_games(&key, &query).await?;
        let Some(game) = pick_game(&games, &query).cloned() else {
            return anyhow::Ok(None);
        };
        let images = fetch_sgdb_images(&key, game.id, kind, anim_filter).await?;
        Ok(Some((
            game.name,
            wrap_found(ArtSource::SteamGridDb, images, Some(MAX_IMAGES)),
            Vec::new(),
        )))
    };
    let gamedb = async {
        if !gamedb_on {
            return anyhow::Ok(None);
        }
        let found = b.metadata.search_gamedb_scoped(&query, false, 8).await?;
        Ok(pick_record(&found, &query, |g| &g.name).map(|g| {
            let imgs = wrap_found(ArtSource::GameDb, gamedb_images(kind, g), Some(MAX_IMAGES));
            (g.name.clone(), imgs, Vec::new())
        }))
    };
    let igdb = async {
        if !igdb_on {
            return anyhow::Ok(None);
        }
        let found = b.metadata.search_igdb(&query).await?;
        Ok(pick_record(&found, &query, |g| &g.name).map(|g| {
            let imgs = wrap_found(ArtSource::Igdb, igdb_images(kind, g), Some(MAX_IMAGES));
            (g.name.clone(), imgs, Vec::new())
        }))
    };
    let lutris = async {
        if !lutris_on {
            return anyhow::Ok(None);
        }
        let found = b.metadata.search_lutris_games(&query).await?;
        let Some(picked) = pick_record(&found, &query, |g| &g.name).cloned() else {
            return anyhow::Ok(None);
        };
        let full = resolve_lutris_record(&b, picked).await;
        let imgs = wrap_found(
            ArtSource::Lutris,
            lutris_images(kind, 1, &full),
            Some(MAX_IMAGES),
        );
        Ok(Some((full.name, imgs, Vec::new())))
    };
    let boxes = async {
        let game = match (own, launchbox, launchbox_pc) {
            (Some(own), _, _) => Some(own),
            (None, Some((app, store)), _) => {
                let games = store.search_launchbox(&app, &query).await?;
                pick_record(&games, &query, |g| &g.name).cloned()
            }
            (None, None, true) => {
                let games = b.metadata.search_launchbox_pc(&query, 12).await;
                pick_record(&games, &query, |g| &g.name).cloned()
            }
            _ => None,
        };
        Ok(game.map(|g| {
            let (found, captions): (Vec<_>, Vec<_>) =
                launchbox_images(kind, &g).into_iter().unzip();
            (g.name, found, captions)
        }))
    };
    let ext_art = async {
        let (found, captions) =
            fetch_extension_art(&b, ext_ctx.0, &ext_ctx.1, &query, kind, ext_cancel).await;
        anyhow::Ok((!found.is_empty()).then(|| (query.clone(), found, captions)))
    };
    let ss = async {
        if rom.is_none() {
            return anyhow::Ok(None);
        }
        let images = b
            .metadata
            .media_art(rom, query.clone(), media_kind(kind))
            .await?;
        Ok(Some((
            query.clone(),
            wrap_found(ArtSource::ScreenScraper, images, None),
            vec![],
        )))
    };
    use futures::{FutureExt as _, StreamExt as _};
    let mut pending = futures::stream::FuturesUnordered::from_iter([
        boxes.boxed(),
        ss.boxed(),
        sgdb.boxed(),
        steam.boxed(),
        gamedb.boxed(),
        igdb.boxed(),
        lutris.boxed(),
        ext_art.boxed(),
    ]);
    while let Some(answer) = pending.next().await {
        if tx.unbounded_send(answer).is_err() {
            break;
        }
    }
    Ok(())
}
