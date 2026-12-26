//! Async search, LaunchBox download, image loading, and dimension probing for
//! [`ArtPicker`].

use gpui_kit::{Context, SharedString};
use irori_core::process::CancellationToken;
use irori_extras::lutris::LutrisGame;
use irori_extras::steamgrid::{self, ApiKey, SgdbGame, SgdbImage};
use irori_extras::web_images::{self, WebShape};
use irori_extras::wiki::{self, SteamArtMatch};
use irori_services::Backend;
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::store_ports::emulation::{LaunchBoxGame, LaunchBoxStatus};

use super::super::text;
use super::{
    ArtAnimationFilter, ArtKind, ArtKindExt as _, ArtPicker, ArtSource, Found, FoundCache,
    MAX_IMAGES, Phase, SIZE_READS, SearchOutcome, gamedb_images, igdb_images, launchbox_images,
    lutris_images, pick_game, search_outcome, steam_images, vndb_images, web_search_query,
};

fn named_game(id: u64, name: &str) -> SgdbGame {
    SgdbGame {
        id,
        name: name.to_owned(),
        release_date: None,
    }
}

fn pick_record<'a, T>(items: &'a [T], query: &str, name: impl Fn(&T) -> &str) -> Option<&'a T> {
    let wanted = irori_services::search::fold(query);
    items
        .iter()
        .find(|item| irori_services::search::fold(name(item)) == wanted)
        .or(items.first())
}

async fn resolve_steam_record(record: SteamArtMatch, language: &str) -> SteamArtMatch {
    let art = wiki::resolve_steam_artwork_in(record.app_id, language).await;
    SteamArtMatch {
        app_id: record.app_id,
        name: art.name.unwrap_or(record.name),
        cover_url: art.cover_url,
        hero_url: art.hero_url,
        header_url: art.header_url,
        logo_url: art.logo_url,
        icon_url: art.icon_url,
    }
}

async fn resolve_lutris_record(b: &Backend, stub: LutrisGame) -> LutrisGame {
    if stub.slug.is_empty() {
        return stub;
    }
    let Some(mut full) = b.lutris_game_by_slug(&stub.slug).await.ok().flatten() else {
        return stub;
    };
    full.cover_url = full.cover_url.or(stub.cover_url);
    full.background_url = full.background_url.or(stub.background_url);
    if full.name.trim().is_empty() {
        full.name = stub.name;
    }
    full
}

async fn fetch_sgdb_images(
    key: &ApiKey,
    game_id: u64,
    kind: ArtKind,
    anim_filter: ArtAnimationFilter,
) -> anyhow::Result<Vec<SgdbImage>> {
    let mut filter = kind.filter();
    filter.types = anim_filter.sgdb_types();
    match kind {
        ArtKind::Background => steamgrid::heroes(key, game_id, &filter).await,
        ArtKind::Logo => steamgrid::logos(key, game_id, &filter).await,
        ArtKind::Icon => steamgrid::icons(key, game_id, &filter).await,
        ArtKind::Cover | ArtKind::Square | ArtKind::Wide => {
            steamgrid::grids(key, game_id, &filter).await
        }
    }
}

pub(super) type ExtArtTuple = (String, String, String, Option<u32>, Option<u32>);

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

pub(super) fn extension_hits_to_found(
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

async fn fetch_extension_art(
    b: &Backend,
    runner: &str,
    app: &str,
    query: &str,
    kind: ArtKind,
) -> (Vec<Found>, Vec<SharedString>) {
    let (slot, off) = (Some(art_kind_slot(kind)), b.working_offline());
    let hits = b
        .ext_host
        .search_artwork_for(runner, app, query, slot, off, CancellationToken::new())
        .await;
    let list = hits
        .into_iter()
        .map(|h| (h.ext_id, h.slot, h.url, h.width, h.height))
        .collect();
    extension_hits_to_found(kind, list)
}

fn wrap_found(source: ArtSource, images: Vec<SgdbImage>, limit: Option<usize>) -> Vec<Found> {
    images
        .into_iter()
        .take(limit.unwrap_or(usize::MAX))
        .map(|image| Found { source, image })
        .collect()
}

impl ArtPicker {
    fn begin_search(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let query = text(&self.query, cx);
        if query.is_empty() {
            return None;
        }
        self.start_searching(cx);
        Some(query)
    }

    fn start_searching(&mut self, cx: &mut Context<Self>) {
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
    }

    fn finish_found(&mut self, name: SharedString, found: Vec<Found>, cx: &mut Context<Self>) {
        self.set_phase(if found.is_empty() {
            Phase::Message(self.kind.none_found(&name))
        } else {
            Phase::Images(name, found)
        });
        self.read_sizes(cx);
        cx.notify();
    }

    fn spawn_game_search<T: 'static>(
        &mut self,
        task: impl std::future::Future<Output = anyhow::Result<T>> + 'static,
        map: impl FnOnce(&mut Self, T) -> Vec<SgdbGame> + 'static,
        cx: &mut Context<Self>,
    ) {
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let mapped = result.map(|val| map(this, val));
                this.apply_game_search(mapped, cx);
            });
        }));
    }

    fn spawn_images(
        &mut self,
        name: SharedString,
        source: ArtSource,
        limit: Option<usize>,
        task: impl std::future::Future<Output = anyhow::Result<Vec<SgdbImage>>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.set_phase(Phase::Loading(name.clone()));
        cx.notify();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(images) => this.finish_found(name, wrap_found(source, images, limit), cx),
                Err(e) => {
                    this.set_phase(Phase::Message(format!("{e:#}").into()));
                    cx.notify();
                }
            });
        }));
    }

    fn apply_game_search(&mut self, result: anyhow::Result<Vec<SgdbGame>>, cx: &mut Context<Self>) {
        match result.map(search_outcome) {
            Ok(SearchOutcome::NoMatch) => {
                self.found.games.clear();
                self.set_phase(Phase::Message(t("library.art.no_games")));
            }
            Ok(SearchOutcome::Single(game)) => {
                self.found.games = vec![game.clone()];
                self.load_images(game, cx);
            }
            Ok(SearchOutcome::Choose(games)) => {
                self.found.games = games;
                self.set_phase(Phase::Games);
            }
            Err(e) => self.set_phase(Phase::Message(format!("{e:#}").into())),
        }
        cx.notify();
    }

    pub(super) fn search(&mut self, cx: &mut Context<Self>) {
        match self.source {
            ArtSource::All => return self.search_all(cx),
            ArtSource::Steam => return self.search_steam(cx),
            ArtSource::GameDb | ArtSource::Igdb | ArtSource::Lutris | ArtSource::Vndb => {
                return self.search_catalog(self.source, cx);
            }
            ArtSource::LaunchBox => return self.search_launchbox(cx),
            ArtSource::Web => return self.search_web(cx),
            ArtSource::SteamGridDb => {}
        }
        let Some(key) = self.sources.key.clone() else {
            return;
        };
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let task = irori_ui::run(
            cx,
            async move { steamgrid::search_games(&key, &query).await },
        );
        self.spawn_game_search(task, |_, games| games, cx);
    }

    fn search_steam(&mut self, cx: &mut Context<Self>) {
        let Some(q) = self.begin_search(cx) else {
            return;
        };
        let lang = irori_ui::i18n::language();
        let linked = self
            .sources
            .linked_steam_app
            .filter(|_| q == self.first_title);
        let task = irori_ui::run(cx, async move {
            if let Some(id) = linked {
                return Ok(vec![
                    resolve_steam_record(SteamArtMatch::from_app(id, q), &lang).await,
                ]);
            }
            wiki::search_steam_artwork_in(&q, &lang).await
        });
        self.spawn_game_search(
            task,
            |this, found| {
                let g = found
                    .iter()
                    .map(|m| named_game(m.app_id, &m.name))
                    .collect();
                this.found.steam = found;
                g
            },
            cx,
        );
    }

    fn search_web(&mut self, cx: &mut Context<Self>) {
        let Some(raw_query) = self.begin_search(cx) else {
            return;
        };
        let (b, kind) = (backend(cx), self.kind);
        let query = web_search_query(&raw_query, kind);
        let (transparent, shape) = match kind {
            ArtKind::Cover => (false, None),
            ArtKind::Square => (false, Some(WebShape::Square)),
            ArtKind::Wide | ArtKind::Background => (false, Some(WebShape::Wide)),
            ArtKind::Logo => (true, None),
            ArtKind::Icon => (true, Some(WebShape::Square)),
        };
        let label: SharedString = raw_query.clone().into();
        let task = irori_ui::run(cx, async move {
            let (web, ext) = futures::join!(
                web_images::search(&query, transparent, shape),
                fetch_extension_art(&b, "", "", &raw_query, kind),
            );
            let imgs = match web {
                Ok(v) => v,
                Err(_) if !ext.0.is_empty() => Vec::new(),
                Err(e) => return Err(e),
            };
            Ok((imgs, ext))
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok((imgs, (ext_found, ext_caps))) => {
                    let mut found: Vec<Found> = imgs
                        .into_iter()
                        .take(MAX_IMAGES)
                        .enumerate()
                        .map(|(ix, i)| Found {
                            source: ArtSource::Web,
                            image: SgdbImage {
                                id: ix as u64,
                                url: i.image_url,
                                thumb: i.thumb_url,
                                width: (i.width > 0).then_some(i.width),
                                height: (i.height > 0).then_some(i.height),
                                mime: None,
                            },
                        })
                        .collect();
                    for (f, c) in ext_found.into_iter().zip(ext_caps) {
                        if !found.iter().any(|x| x.image.url == f.image.url) {
                            this.captions.insert(f.image.url.clone(), c);
                            found.push(f);
                        }
                    }
                    this.finish_found(label, found, cx);
                }
                Err(_) => {
                    this.set_phase(Phase::Message(t("library.art.web_failed")));
                    cx.notify();
                }
            });
        }));
    }

    fn search_catalog(&mut self, source: ArtSource, cx: &mut Context<Self>) {
        let Some(q) = self.begin_search(cx) else {
            return;
        };
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut cache = FoundCache::default();
            let games = match source {
                ArtSource::GameDb => {
                    cache.gamedb = b.search_gamedb_scoped(&q, false, 8).await?;
                    cache
                        .gamedb
                        .iter()
                        .map(|x| named_game(x.id, &x.name))
                        .collect()
                }
                ArtSource::Igdb => {
                    cache.igdb = b.search_igdb(&q).await?;
                    cache
                        .igdb
                        .iter()
                        .map(|x| named_game(x.id, &x.name))
                        .collect()
                }
                ArtSource::Lutris => {
                    cache.lutris = b.search_lutris_games(&q).await?;
                    cache
                        .lutris
                        .iter()
                        .enumerate()
                        .map(|(i, x)| named_game(i as u64 + 1, &x.name))
                        .collect()
                }
                _ => {
                    cache.vndb = b.search_vndb(&q).await?;
                    cache
                        .vndb
                        .iter()
                        .filter_map(|n| Some(named_game(n.number()?, &n.title)))
                        .collect()
                }
            };
            Ok((games, cache))
        });
        self.spawn_game_search(
            task,
            |this, (games, cache)| {
                this.found = cache;
                games
            },
            cx,
        );
    }

    fn search_all(&mut self, cx: &mut Context<Self>) {
        let searchable = self.searchable();
        if searchable.len() < 2 {
            return;
        }
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        self.found = FoundCache::default();
        let (b, kind, anim_filter) = (backend(cx), self.kind, self.anim_filter);
        let (key, steam_on, gamedb_on, igdb_on, lutris_on, launchbox_pc) = (
            self.sources.key.clone(),
            self.sources.steam_on,
            self.sources.gamedb_on,
            self.sources.igdb_on,
            self.sources.lutris_on,
            self.sources.launchbox_pc,
        );
        let launchbox = self
            .sources
            .rom
            .clone()
            .zip(crate::emulation_store(cx))
            .filter(|(_, store)| store.launchbox_status() == LaunchBoxStatus::Ready);
        let own = launchbox
            .as_ref()
            .filter(|_| query == self.first_title)
            .and_then(|(app, store)| store.launchbox_game(app));
        let attempted = searchable
            .iter()
            .filter(|s| **s != ArtSource::LaunchBox || launchbox.is_some() || launchbox_pc)
            .count();
        let language = irori_ui::i18n::language();
        let linked = self
            .sources
            .linked_steam_app
            .filter(|_| query == self.first_title);
        let ext_ctx = match (&self.sources.rom, linked) {
            (Some(r), _) => ("emulation", r.clone()),
            (None, Some(id)) => ("steam", id.to_string()),
            (None, None) => ("", String::new()),
        };
        let query_label: SharedString = query.clone().into();
        let task = irori_ui::run(cx, async move {
            let steam = async {
                if !steam_on {
                    return anyhow::Ok(None);
                }
                let record = if let Some(app_id) = linked {
                    SteamArtMatch::from_app(app_id, query.clone())
                } else {
                    let matches = wiki::search_steam_artwork_in(&query, &language).await?;
                    let Some(rec) = pick_record(&matches, &query, |m| &m.name).cloned() else {
                        return anyhow::Ok(None);
                    };
                    rec
                };
                let record = resolve_steam_record(record, &language).await;
                let found = wrap_found(ArtSource::Steam, steam_images(kind, &record), None);
                Ok(Some((record.name, found, Vec::new())))
            };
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
                let found = b.search_gamedb_scoped(&query, false, 8).await?;
                Ok(pick_record(&found, &query, |g| &g.name).map(|g| {
                    let imgs =
                        wrap_found(ArtSource::GameDb, gamedb_images(kind, g), Some(MAX_IMAGES));
                    (g.name.clone(), imgs, Vec::new())
                }))
            };
            let igdb = async {
                if !igdb_on {
                    return anyhow::Ok(None);
                }
                let found = b.search_igdb(&query).await?;
                Ok(pick_record(&found, &query, |g| &g.name).map(|g| {
                    let imgs = wrap_found(ArtSource::Igdb, igdb_images(kind, g), Some(MAX_IMAGES));
                    (g.name.clone(), imgs, Vec::new())
                }))
            };
            let lutris = async {
                if !lutris_on {
                    return anyhow::Ok(None);
                }
                let found = b.search_lutris_games(&query).await?;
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
                        let games = b.search_launchbox_pc(&query, 12).await;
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
                    fetch_extension_art(&b, ext_ctx.0, &ext_ctx.1, &query, kind).await;
                anyhow::Ok((!found.is_empty()).then(|| (query.clone(), found, captions)))
            };
            let (boxes, sgdb, steam, gamedb, igdb, lutris, ext_art) =
                futures::join!(boxes, sgdb, steam, gamedb, igdb, lutris, ext_art);
            Ok([boxes, sgdb, steam, gamedb, igdb, lutris, ext_art]
                .map(|ans| ans.map_err(|e| format!("{e:#}"))))
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let next_phase = match result {
                    Ok(answers) => {
                        let (mut found, mut name, mut errors) = (Vec::new(), None, Vec::new());
                        for answer in answers {
                            match answer {
                                Ok(Some((game, images, captions))) => {
                                    name.get_or_insert(game);
                                    for (f, c) in images.iter().zip(captions) {
                                        this.captions.insert(f.image.url.clone(), c);
                                    }
                                    found.extend(images);
                                }
                                Ok(None) => {}
                                Err(e) => errors.push(e),
                            }
                        }
                        if !found.is_empty() {
                            Phase::Images(name.map(Into::into).unwrap_or(query_label), found)
                        } else if errors.len() == attempted {
                            Phase::Message(errors.join("\n").into())
                        } else {
                            Phase::Message(kind.none_found(&query_label))
                        }
                    }
                    Err(e) => Phase::Message(format!("{e:#}").into()),
                };
                this.set_phase(next_phase);
                this.read_sizes(cx);
                cx.notify();
            });
        }));
    }

    fn store_launchbox(&mut self, found: Vec<LaunchBoxGame>) -> Vec<SgdbGame> {
        let games = found
            .iter()
            .map(|g| named_game(u64::from(g.id), &g.name))
            .collect();
        self.found.launchbox = found;
        games
    }

    fn search_launchbox(&mut self, cx: &mut Context<Self>) {
        if self.sources.rom.is_none() && self.sources.launchbox_pc {
            if let Some(q) = self.begin_search(cx) {
                let b = backend(cx);
                let task =
                    irori_ui::run(cx, async move { Ok(b.search_launchbox_pc(&q, 12).await) });
                self.spawn_game_search(task, Self::store_launchbox, cx);
            }
            return;
        }
        let (Some(store), Some(app)) = (crate::emulation_store(cx), self.sources.rom.clone())
        else {
            return;
        };
        match store.launchbox_status() {
            LaunchBoxStatus::Missing => {
                self.set_phase(Phase::NoLaunchBox);
                cx.notify();
                return;
            }
            LaunchBoxStatus::Downloading => return self.download_launchbox(cx),
            LaunchBoxStatus::Ready => {}
        }
        let query = text(&self.query, cx);
        let own = (query.is_empty() || query == self.first_title)
            .then(|| store.launchbox_game(&app))
            .flatten();
        if query.is_empty() && own.is_none() {
            self.set_phase(Phase::Idle);
            cx.notify();
            return;
        }
        self.start_searching(cx);
        let task = irori_ui::run(cx, async move {
            match own {
                Some(own) => Ok(vec![own]),
                None => store.search_launchbox(&app, &query).await,
            }
        });
        self.spawn_game_search(task, Self::store_launchbox, cx);
    }

    pub(crate) fn download_launchbox(&mut self, cx: &mut Context<Self>) {
        let Some(task) = irori_ui::import_dialogs::turn_on_and_download_launchbox(cx) else {
            return;
        };
        self.set_phase(Phase::Downloading);
        cx.notify();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.set_phase(Phase::Idle);
                        this.search(cx);
                    }
                    Err(e) => this.set_phase(Phase::Message(format!("{e:#}").into())),
                }
                cx.notify();
            });
        }));
    }

    fn read_sizes(&mut self, cx: &mut Context<Self>) {
        let Phase::Images(_, found) = &self.phase else {
            return;
        };
        let mut unknown = Vec::new();
        for f in found {
            if let Some(size) = f.image.size() {
                self.sizes.insert(f.image.url.clone(), size);
            } else if !self.sizes.contains_key(&f.image.url) {
                unknown.push(f.image.url.clone());
            }
        }
        if unknown.is_empty() {
            return;
        }
        let task = irori_ui::run(cx, async move {
            use futures::StreamExt as _;
            Ok(futures::stream::iter(unknown)
                .map(|url| async move {
                    let s = irori_extras::image_size::fetch(&url).await.ok().flatten()?;
                    Some((url, s))
                })
                .buffer_unordered(SIZE_READS)
                .filter_map(|s| async move { s })
                .collect::<Vec<_>>()
                .await)
        });
        self._sizes_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(sizes) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.sizes.extend(sizes);
                    cx.notify();
                });
            }
        }));
    }

    pub(super) fn load_images(&mut self, game: SgdbGame, cx: &mut Context<Self>) {
        self.cursor = None;
        let name: SharedString = game.name.clone().into();
        match self.source {
            ArtSource::LaunchBox => {
                let mut found = Vec::new();
                if let Some(g) = self
                    .found
                    .launchbox
                    .iter()
                    .find(|g| u64::from(g.id) == game.id)
                {
                    for (f, caption) in launchbox_images(self.kind, g) {
                        self.captions.insert(f.image.url.clone(), caption);
                        found.push(f);
                    }
                }
                self.finish_found(name, found, cx);
            }
            ArtSource::Lutris => {
                let idx = game.id.saturating_sub(1) as usize;
                let Some(stub) = self.found.lutris.get(idx).cloned() else {
                    return self.finish_found(name, Vec::new(), cx);
                };
                let (b, kind, gid) = (backend(cx), self.kind, game.id);
                let task = irori_ui::run(cx, async move {
                    Ok(lutris_images(
                        kind,
                        gid,
                        &resolve_lutris_record(&b, stub).await,
                    ))
                });
                self.spawn_images(name, ArtSource::Lutris, None, task, cx);
            }
            ArtSource::Steam => {
                let rec = self
                    .found
                    .steam
                    .iter()
                    .find(|m| m.app_id == game.id)
                    .cloned()
                    .unwrap_or_else(|| SteamArtMatch::from_app(game.id, game.name));
                let (kind, lang) = (self.kind, irori_ui::i18n::language());
                let task = irori_ui::run(cx, async move {
                    Ok(steam_images(kind, &resolve_steam_record(rec, &lang).await))
                });
                self.spawn_images(name, ArtSource::Steam, None, task, cx);
            }
            source @ (ArtSource::GameDb | ArtSource::Igdb | ArtSource::Vndb) => {
                let (f, kind, gid) = (&self.found, self.kind, game.id);
                let images = match source {
                    ArtSource::GameDb => f
                        .gamedb
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| gamedb_images(kind, g)),
                    ArtSource::Igdb => f
                        .igdb
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| igdb_images(kind, g)),
                    _ => f
                        .vndb
                        .iter()
                        .find(|n| n.number() == Some(gid))
                        .map(|n| vndb_images(kind, n)),
                };
                self.finish_found(
                    name,
                    wrap_found(source, images.unwrap_or_default(), None),
                    cx,
                );
            }
            _ => {
                let Some(key) = self.sources.key.clone() else {
                    return;
                };
                self.active_sgdb_game = Some(game.clone());
                let (kind, anim_filter) = (self.kind, self.anim_filter);
                let task = irori_ui::run(cx, async move {
                    fetch_sgdb_images(&key, game.id, kind, anim_filter).await
                });
                self.spawn_images(name, ArtSource::SteamGridDb, Some(MAX_IMAGES), task, cx);
            }
        }
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
