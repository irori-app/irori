//! Async search, LaunchBox download, image loading, and dimension probing for
//! [`ArtPicker`].

use gpui_kit::{Context, SharedString};
use irori_extras::steamgrid::{self, ApiKey, SgdbGame, SgdbImage};
use irori_extras::web_images::{self, WebShape};
use irori_extras::wiki::{self, SteamArtMatch};
use irori_services::screenscraper::RomMedia as _;
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::store_ports::emulation::LaunchBoxStatus;

use super::super::text;
use super::{
    ArtAnimationFilter, ArtKind, ArtKindExt as _, ArtPicker, ArtSource, Found, FoundCache,
    MAX_IMAGES, Phase, SIZE_READS, SearchOutcome, gamedb_images, igdb_images, launchbox_images,
    lutris_images, pick_game, search_outcome, steam_images, vndb_images, web_search_query,
};

fn media_kind(kind: ArtKind) -> &'static str {
    match kind {
        ArtKind::Cover => "cover",
        ArtKind::Logo => "logo",
        ArtKind::Background => "background",
        _ => "",
    }
}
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

mod records;
use records::{resolve_lutris_record, resolve_steam_record};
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
        _ => steamgrid::grids(key, game_id, &filter).await,
    }
}

fn wrap_found(source: ArtSource, images: Vec<SgdbImage>, limit: Option<usize>) -> Vec<Found> {
    let iter = images.into_iter();
    match limit {
        Some(n) => iter.take(n).map(|image| Found { source, image }).collect(),
        None => iter.map(|image| Found { source, image }).collect(),
    }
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
        let key = match self.source {
            ArtSource::ScreenScraper => {
                let Some(query) = self.begin_search(cx) else {
                    return;
                };
                let b = backend(cx);
                let name = query.clone().into();
                let rom = self.sources.rom.clone();
                let kind = media_kind(self.kind);
                let task =
                    irori_ui::run(cx, async move { Ok(b.media_art(rom, query, kind).await?) });
                return self.spawn_images(name, ArtSource::ScreenScraper, None, task, cx);
            }
            ArtSource::All => return self.search_all(cx),
            ArtSource::Steam => return self.search_steam(cx),
            ArtSource::GameDb => return self.search_gamedb(cx),
            ArtSource::SteamGridDb => match self.sources.key.clone() {
                Some(key) => Some(key),
                None => return,
            },
            ArtSource::Igdb => None,
            ArtSource::LaunchBox => return self.search_launchbox(cx),
            ArtSource::Lutris => return self.search_lutris(cx),
            ArtSource::Vndb => return self.search_vndb(cx),
            ArtSource::Web => return self.search_web(cx),
        };
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            match key {
                Some(key) => Ok((steamgrid::search_games(&key, &query).await?, Vec::new())),
                None => {
                    let found = b.search_igdb(&query).await?;
                    let games = found.iter().map(|g| named_game(g.id, &g.name)).collect();
                    Ok((games, found))
                }
            }
        });
        self.spawn_game_search(
            task,
            |this, (games, found)| {
                this.found.igdb = found;
                games
            },
            cx,
        );
    }

    fn search_steam(&mut self, cx: &mut Context<Self>) {
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let language = irori_ui::i18n::language();
        let linked = self
            .sources
            .linked_steam_app
            .filter(|_| query == self.first_title);
        let task = irori_ui::run(cx, async move {
            if let Some(app_id) = linked {
                let rec =
                    resolve_steam_record(SteamArtMatch::from_app(app_id, query), &language).await;
                return Ok(vec![rec]);
            }
            wiki::search_steam_artwork_in(&query, &language).await
        });
        self.spawn_game_search(
            task,
            |this, found| {
                let games = found
                    .iter()
                    .map(|m| named_game(m.app_id, &m.name))
                    .collect();
                this.found.steam = found;
                games
            },
            cx,
        );
    }

    fn search_web(&mut self, cx: &mut Context<Self>) {
        let Some(raw_query) = self.begin_search(cx) else {
            return;
        };
        let kind = self.kind;
        let query = web_search_query(&raw_query, kind);
        let (transparent, shape) = match kind {
            ArtKind::Cover => (false, None),
            ArtKind::Square => (false, Some(WebShape::Square)),
            ArtKind::Wide | ArtKind::Background => (false, Some(WebShape::Wide)),
            ArtKind::Logo => (true, None),
            ArtKind::Icon => (true, Some(WebShape::Square)),
        };
        let label: SharedString = raw_query.into();
        let task = irori_ui::run(cx, async move {
            web_images::search(&query, transparent, shape).await
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(images) => {
                    let found = images
                        .into_iter()
                        .take(MAX_IMAGES)
                        .enumerate()
                        .map(|(ix, img)| Found {
                            source: ArtSource::Web,
                            image: SgdbImage {
                                id: ix as u64,
                                url: img.image_url,
                                thumb: img.thumb_url,
                                width: (img.width > 0).then_some(img.width),
                                height: (img.height > 0).then_some(img.height),
                                mime: None,
                            },
                        })
                        .collect();
                    this.finish_found(label, found, cx);
                }
                Err(_) => {
                    this.set_phase(Phase::Message(t("library.art.web_failed")));
                    cx.notify();
                }
            });
        }));
    }

    fn search_gamedb(&mut self, cx: &mut Context<Self>) {
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.search_gamedb_scoped(&query, false, 8).await },
        );
        self.spawn_game_search(
            task,
            |this, found| {
                let games = found.iter().map(|g| named_game(g.id, &g.name)).collect();
                this.found.gamedb = found;
                games
            },
            cx,
        );
    }

    fn search_lutris(&mut self, cx: &mut Context<Self>) {
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_lutris_games(&query).await });
        self.spawn_game_search(
            task,
            |this, found| {
                let games = found
                    .iter()
                    .enumerate()
                    .map(|(ix, g)| named_game(ix as u64 + 1, &g.name))
                    .collect();
                this.found.lutris = found;
                games
            },
            cx,
        );
    }

    fn search_vndb(&mut self, cx: &mut Context<Self>) {
        let Some(query) = self.begin_search(cx) else {
            return;
        };
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_vndb(&query).await });
        self.spawn_game_search(
            task,
            |this, found| {
                let games = found
                    .iter()
                    .filter_map(|n| Some(named_game(n.number()?, &n.title)))
                    .collect();
                this.found.vndb = found;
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
        let rom = self
            .sources
            .rom
            .clone()
            .filter(|_| self.sources.screenscraper);
        let attempted = searchable
            .iter()
            .filter(|s| **s != ArtSource::LaunchBox || launchbox.is_some() || launchbox_pc)
            .count();
        let language = irori_ui::i18n::language();
        let linked = self
            .sources
            .linked_steam_app
            .filter(|_| query == self.first_title);
        let query_label: SharedString = query.clone().into();
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let task = irori_ui::run(cx, async move {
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
            let ss = async {
                if rom.is_none() {
                    return anyhow::Ok(None);
                }
                let images = b.media_art(rom, query.clone(), media_kind(kind)).await?;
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
            ]);
            while let Some(answer) = pending.next().await {
                if tx.unbounded_send(answer).is_err() {
                    break;
                }
            }
            Ok(())
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            let mut images = vec![];
            let mut urls = std::collections::HashSet::new();
            let mut errors = vec![];
            while let Some(answer) = rx.next().await {
                match answer {
                    Ok(Some((_, incoming, captions))) => {
                        if incoming.is_empty() {
                            continue;
                        }
                        if this
                            .update(cx, |this, cx| {
                                for (f, c) in incoming.iter().zip(captions) {
                                    this.captions.insert(f.image.url.clone(), c);
                                }
                                images.extend(
                                    incoming
                                        .into_iter()
                                        .filter(|f| urls.insert(f.image.url.clone())),
                                );
                                this.set_phase(Phase::Images(query_label.clone(), images.clone()));
                                cx.notify();
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => errors.push(format!("{e:#}")),
                }
            }
            if let Err(e) = task.await {
                errors.push(format!("{e:#}"));
            }
            this.update(cx, |this, cx| {
                if images.is_empty() {
                    let message = if errors.len() >= attempted && !errors.is_empty() {
                        errors.join("\n").into()
                    } else {
                        kind.none_found(&query_label)
                    };
                    this.set_phase(Phase::Message(message));
                }
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn search_launchbox(&mut self, cx: &mut Context<Self>) {
        if self.sources.rom.is_none() && self.sources.launchbox_pc {
            let Some(query) = self.begin_search(cx) else {
                return;
            };
            let b = backend(cx);
            let task = irori_ui::run(
                cx,
                async move { Ok(b.search_launchbox_pc(&query, 12).await) },
            );
            self.spawn_game_search(
                task,
                |this, found| {
                    let games = found
                        .iter()
                        .map(|g| named_game(u64::from(g.id), &g.name))
                        .collect();
                    this.found.launchbox = found;
                    games
                },
                cx,
            );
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
        self.spawn_game_search(
            task,
            |this, found| {
                let games = found
                    .iter()
                    .map(|g| named_game(u64::from(g.id), &g.name))
                    .collect();
                this.found.launchbox = found;
                games
            },
            cx,
        );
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
            match f.image.size() {
                Some(size) => {
                    self.sizes.insert(f.image.url.clone(), size);
                }
                None if !self.sizes.contains_key(&f.image.url) => {
                    unknown.push(f.image.url.clone());
                }
                None => {}
            }
        }
        if unknown.is_empty() {
            return;
        }
        let task = irori_ui::run(cx, async move {
            use futures::StreamExt as _;
            let sizes: Vec<(String, (u32, u32))> = futures::stream::iter(unknown)
                .map(|url| async move {
                    irori_extras::image_size::fetch(&url)
                        .await
                        .ok()
                        .flatten()
                        .map(|s| (url, s))
                })
                .buffer_unordered(SIZE_READS)
                .filter_map(|s| async move { s })
                .collect()
                .await;
            Ok(sizes)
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
                let kind = self.kind;
                let boxes = self
                    .found
                    .launchbox
                    .iter()
                    .find(|g| u64::from(g.id) == game.id)
                    .map(|g| launchbox_images(kind, g))
                    .unwrap_or_default();
                let found = boxes
                    .into_iter()
                    .map(|(f, caption)| {
                        self.captions.insert(f.image.url.clone(), caption);
                        f
                    })
                    .collect();
                self.finish_found(name, found, cx);
            }
            ArtSource::GameDb => {
                let images = self
                    .found
                    .gamedb
                    .iter()
                    .find(|g| g.id == game.id)
                    .map(|g| gamedb_images(self.kind, g));
                self.finish_found(
                    name,
                    wrap_found(ArtSource::GameDb, images.unwrap_or_default(), None),
                    cx,
                );
            }
            ArtSource::Lutris => {
                let Some(stub) = self
                    .found
                    .lutris
                    .get(game.id.saturating_sub(1) as usize)
                    .cloned()
                else {
                    self.finish_found(name, Vec::new(), cx);
                    return;
                };
                let (b, kind, gid) = (backend(cx), self.kind, game.id);
                let task = irori_ui::run(cx, async move {
                    let full = resolve_lutris_record(&b, stub).await;
                    Ok(lutris_images(kind, gid, &full))
                });
                self.spawn_images(name, ArtSource::Lutris, None, task, cx);
            }
            ArtSource::Steam => {
                let record = self
                    .found
                    .steam
                    .iter()
                    .find(|m| m.app_id == game.id)
                    .cloned()
                    .unwrap_or_else(|| SteamArtMatch::from_app(game.id, game.name.clone()));
                let (kind, language) = (self.kind, irori_ui::i18n::language());
                let task = irori_ui::run(cx, async move {
                    Ok(steam_images(
                        kind,
                        &resolve_steam_record(record, &language).await,
                    ))
                });
                self.spawn_images(name, ArtSource::Steam, None, task, cx);
            }
            source @ (ArtSource::Igdb | ArtSource::Vndb) => {
                let images = if source == ArtSource::Igdb {
                    self.found
                        .igdb
                        .iter()
                        .find(|g| g.id == game.id)
                        .map(|g| igdb_images(self.kind, g))
                } else {
                    self.found
                        .vndb
                        .iter()
                        .find(|n| n.number() == Some(game.id))
                        .map(|n| vndb_images(self.kind, n))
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

async fn merged_steam(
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
