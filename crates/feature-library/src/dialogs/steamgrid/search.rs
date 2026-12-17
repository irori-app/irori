//! Async search, LaunchBox download, image loading, and dimension probing for
//! [`ArtPicker`].

use gpui_kit::{Context, SharedString};
use irori_emulation::LaunchBoxStatus;
use irori_extras::steamgrid::{self, SgdbGame, SgdbImage};
use irori_extras::web_images::{self, WebShape};
use irori_extras::wiki::{self, SteamArtMatch};
use irori_ui::backend;
use irori_ui::i18n::t;

use super::{
    ArtKind, ArtPicker, ArtSource, Found, MAX_IMAGES, Phase, SIZE_READS, SearchOutcome,
    igdb_images, launchbox_images, pick_game, search_outcome, steam_images, vndb_images,
    web_search_query,
};

impl ArtPicker {
    fn apply_game_search(&mut self, result: anyhow::Result<Vec<SgdbGame>>, cx: &mut Context<Self>) {
        match result.map(search_outcome) {
            Ok(SearchOutcome::NoMatch) => {
                self.games.clear();
                self.set_phase(Phase::Message(t("library.art.no_games")));
            }
            Ok(SearchOutcome::Single(game)) => {
                self.games = vec![game.clone()];
                self.load_images(game, cx);
            }
            Ok(SearchOutcome::Choose(games)) => {
                self.games = games;
                self.set_phase(Phase::Games);
            }
            Err(e) => self.set_phase(Phase::Message(format!("{e:#}").into())),
        }
    }

    pub(super) fn search(&mut self, cx: &mut Context<Self>) {
        let key = match self.source {
            ArtSource::All => return self.search_all(cx),
            ArtSource::Steam => return self.search_steam(cx),
            ArtSource::SteamGridDb => match self.key.clone() {
                Some(key) => Some(key),
                None => return,
            },
            ArtSource::Igdb => None,
            ArtSource::LaunchBox => return self.search_launchbox(cx),
            ArtSource::Vndb => return self.search_vndb(cx),
            ArtSource::Web => return self.search_web(cx),
        };
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            match key {
                Some(key) => Ok((steamgrid::search_games(&key, &query).await?, Vec::new())),
                None => {
                    let found = b.search_igdb(&query).await?;
                    let games = found
                        .iter()
                        .map(|g| SgdbGame {
                            id: g.id,
                            name: g.name.clone(),
                            release_date: None,
                        })
                        .collect();
                    Ok((games, found))
                }
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|(games, found)| {
                    this.igdb_found = found;
                    games
                });
                this.apply_game_search(result, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search Steam's public store search (zero API key).
    fn search_steam(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
        let language = irori_ui::i18n::language();
        let linked = self.linked_steam_app.filter(|_| query == self.first_title);
        let task = irori_ui::run(cx, async move {
            if let Some(app_id) = linked {
                let art = wiki::resolve_steam_artwork_in(app_id, &language).await;
                let mut record = SteamArtMatch::from_app(app_id, art.name.unwrap_or(query));
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                return Ok(vec![record]);
            }
            wiki::search_steam_artwork_in(&query, &language).await
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|found| {
                    let games = found
                        .iter()
                        .map(|m| SgdbGame {
                            id: m.app_id,
                            name: m.name.clone(),
                            release_date: None,
                        })
                        .collect::<Vec<_>>();
                    this.steam_found = found;
                    games
                });
                this.apply_game_search(result, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search web images directly (DuckDuckGo -> Bing -> Google), only when
    /// explicitly opened on or switched to the "Web" tab.
    fn search_web(&mut self, cx: &mut Context<Self>) {
        let raw_query = self.query.read(cx).value().trim().to_string();
        if raw_query.is_empty() {
            return;
        }
        let kind = self.kind;
        let query = web_search_query(&raw_query, kind);
        let (transparent, shape) = match kind {
            ArtKind::Cover => (false, None),
            ArtKind::Square => (false, Some(WebShape::Square)),
            ArtKind::Wide | ArtKind::Background => (false, Some(WebShape::Wide)),
            ArtKind::Logo => (true, None),
            ArtKind::Icon => (true, Some(WebShape::Square)),
        };
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
        let label: SharedString = raw_query.into();
        let task = irori_ui::run(cx, async move {
            web_images::search(&query, transparent, shape).await
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let next_phase = match result {
                    Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&label)),
                    Ok(images) => {
                        let found: Vec<Found> = images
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
                                },
                            })
                            .collect();
                        Phase::Images(label, found)
                    }
                    Err(_) => Phase::Message(t("library.art.web_failed")),
                };
                this.set_phase(next_phase);
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search VNDB alone; its novels already hold their images.
    fn search_vndb(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_vndb(&query).await });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|found| {
                    let games = found
                        .iter()
                        .filter_map(|n| {
                            Some(SgdbGame {
                                id: n.number()?,
                                name: n.title.clone(),
                                release_date: None,
                            })
                        })
                        .collect::<Vec<_>>();
                    this.vndb_found = found;
                    games
                });
                this.apply_game_search(result, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search every source at once: each takes the game its search means
    /// ([`pick_game`]; a ROM's own LaunchBox match for its title), and their
    /// pictures show together, LaunchBox's boxes first. A source that fails
    /// leaves the others' pictures; only all failing says why.
    fn search_all(&mut self, cx: &mut Context<Self>) {
        let searchable = self.searchable();
        if searchable.len() < 2 {
            return;
        }
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.games.clear();
        self.steam_found.clear();
        self.igdb_found.clear();
        self.launchbox_found.clear();
        self.set_phase(Phase::Searching);
        cx.notify();
        let (b, kind) = (backend(cx), self.kind);
        let (key, steam_on, igdb_on) = (self.key.clone(), self.steam_on, self.igdb_on);
        // LaunchBox takes part once its game list is here; its pill offers
        // the download otherwise.
        let launchbox = self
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
            .filter(|s| **s != ArtSource::LaunchBox || launchbox.is_some())
            .count();
        let language = irori_ui::i18n::language();
        let linked = self.linked_steam_app.filter(|_| query == self.first_title);
        let task = irori_ui::run(cx, async move {
            let steam = async {
                if !steam_on {
                    return anyhow::Ok(None);
                }
                let mut record = if let Some(app_id) = linked {
                    SteamArtMatch::from_app(app_id, query.clone())
                } else {
                    let matches = wiki::search_steam_artwork_in(&query, &language).await?;
                    let games: Vec<SgdbGame> = matches
                        .iter()
                        .map(|m| SgdbGame {
                            id: m.app_id,
                            name: m.name.clone(),
                            release_date: None,
                        })
                        .collect();
                    let Some(picked) = pick_game(&games, &query) else {
                        return anyhow::Ok(None);
                    };
                    let Some(record) = matches.into_iter().find(|m| m.app_id == picked.id) else {
                        return anyhow::Ok(None);
                    };
                    record
                };
                let art = wiki::resolve_steam_artwork_in(record.app_id, &language).await;
                if let Some(name) = art.name {
                    record.name = name;
                }
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                let found = steam_images(kind, &record)
                    .into_iter()
                    .map(|image| Found {
                        source: ArtSource::Steam,
                        image,
                    })
                    .collect::<Vec<_>>();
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
                let filter = kind.filter();
                let images = match kind {
                    ArtKind::Background => steamgrid::heroes(&key, game.id, &filter).await?,
                    ArtKind::Logo => steamgrid::logos(&key, game.id, &filter).await?,
                    ArtKind::Icon => steamgrid::icons(&key, game.id, &filter).await?,
                    ArtKind::Cover | ArtKind::Square | ArtKind::Wide => {
                        steamgrid::grids(&key, game.id, &filter).await?
                    }
                };
                let found = images
                    .into_iter()
                    .take(MAX_IMAGES)
                    .map(|image| Found {
                        source: ArtSource::SteamGridDb,
                        image,
                    })
                    .collect::<Vec<_>>();
                Ok(Some((game.name, found, Vec::new())))
            };
            let igdb = async {
                if !igdb_on {
                    return anyhow::Ok(None);
                }
                let found = b.search_igdb(&query).await?;
                let games: Vec<SgdbGame> = found
                    .iter()
                    .map(|g| SgdbGame {
                        id: g.id,
                        name: g.name.clone(),
                        release_date: None,
                    })
                    .collect();
                let Some(game) = pick_game(&games, &query) else {
                    return anyhow::Ok(None);
                };
                let record = found.iter().find(|g| g.id == game.id);
                Ok(record.map(|g| {
                    let found = igdb_images(kind, g)
                        .into_iter()
                        .take(MAX_IMAGES)
                        .map(|image| Found {
                            source: ArtSource::Igdb,
                            image,
                        })
                        .collect::<Vec<_>>();
                    (g.name.clone(), found, Vec::new())
                }))
            };
            let boxes = async {
                let game = match (own, launchbox) {
                    (Some(own), _) => Some(own),
                    (None, Some((app, store))) => {
                        let games = store.search_launchbox(&app, &query).await?;
                        let named: Vec<SgdbGame> = games
                            .iter()
                            .map(|g| SgdbGame {
                                id: u64::from(g.id),
                                name: g.name.clone(),
                                release_date: None,
                            })
                            .collect();
                        pick_game(&named, &query)
                            .and_then(|p| games.iter().find(|g| u64::from(g.id) == p.id))
                            .cloned()
                    }
                    _ => None,
                };
                Ok(game.map(|g| {
                    let (found, captions): (Vec<_>, Vec<_>) =
                        launchbox_images(&g).into_iter().unzip();
                    (g.name, found, captions)
                }))
            };
            let (boxes, sgdb, steam, igdb) = futures::join!(boxes, sgdb, steam, igdb);
            Ok([boxes, sgdb, steam, igdb].map(|answer| answer.map_err(|e| format!("{e:#}"))))
        });
        let query: SharedString = self.query.read(cx).value().trim().to_string().into();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let next_phase = match result {
                    Ok(answers) => {
                        let mut found = Vec::new();
                        let mut name = None;
                        let mut errors = Vec::new();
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
                            Phase::Images(name.map(Into::into).unwrap_or(query), found)
                        } else if errors.len() == attempted {
                            Phase::Message(errors.join("\n").into())
                        } else {
                            Phase::Message(kind.none_found(&query))
                        }
                    }
                    Err(e) => Phase::Message(format!("{e:#}").into()),
                };
                this.set_phase(next_phase);
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Show the boxes of the game the ROM library matched, or search the
    /// system's LaunchBox games for what the user typed.
    fn search_launchbox(&mut self, cx: &mut Context<Self>) {
        let (Some(store), Some(app)) = (crate::emulation_store(cx), self.rom.clone()) else {
            return;
        };
        match store.launchbox_status() {
            LaunchBoxStatus::Missing => {
                self.set_phase(Phase::NoLaunchBox);
                cx.notify();
                return;
            }
            // A download already runs: wait for it, then search.
            LaunchBoxStatus::Downloading => return self.download_launchbox(cx),
            LaunchBoxStatus::Ready => {}
        }
        let query = self.query.read(cx).value().trim().to_string();
        let own = (query.is_empty() || query == self.first_title)
            .then(|| store.launchbox_game(&app))
            .flatten();
        if query.is_empty() && own.is_none() {
            self.set_phase(Phase::Idle);
            cx.notify();
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.set_phase(Phase::Searching);
        cx.notify();
        // The ROM's own match goes straight to its boxes; anything else the
        // user typed searches the system's games.
        let task = irori_ui::run(cx, async move {
            match own {
                Some(own) => Ok(vec![own]),
                None => store.search_launchbox(&app, &query).await,
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|found| {
                    let games: Vec<SgdbGame> = found
                        .iter()
                        .map(|g| SgdbGame {
                            id: u64::from(g.id),
                            name: g.name.clone(),
                            release_date: None,
                        })
                        .collect();
                    this.launchbox_found = found;
                    games
                });
                this.apply_game_search(result, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Download LaunchBox's game list (the user asked, which turns
    /// `iroriLaunchBox` on, as the text above the button says), then show
    /// the boxes.
    pub(crate) fn download_launchbox(&mut self, cx: &mut Context<Self>) {
        let Some(task) = crate::launchbox::turn_on_and_download(cx) else {
            return;
        };
        self.set_phase(Phase::Downloading);
        cx.notify();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.set_phase(Phase::Idle);
                        this.search(cx);
                    }
                    Err(e) => this.set_phase(Phase::Message(format!("{e:#}").into())),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Note the sizes the shown pictures' sources gave, and read the others'
    /// from their first bytes, a few at a time, off the UI thread.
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
                None if !self.sizes.contains_key(&f.image.url) => unknown.push(f.image.url.clone()),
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
                    let size = irori_extras::image_size::fetch(&url).await;
                    size.ok().flatten().map(|s| (url, s))
                })
                .buffer_unordered(SIZE_READS)
                .filter_map(|s| async move { s })
                .collect()
                .await;
            Ok(sizes)
        });
        self._sizes_task = Some(cx.spawn(async move |this, cx| {
            let Ok(sizes) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.sizes.extend(sizes);
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn load_images(&mut self, game: SgdbGame, cx: &mut Context<Self>) {
        self.cursor = None;
        let name: SharedString = game.name.clone().into();
        if self.source == ArtSource::LaunchBox {
            let boxes = self
                .launchbox_found
                .iter()
                .find(|g| u64::from(g.id) == game.id)
                .map(launchbox_images)
                .unwrap_or_default();
            let mut found = Vec::with_capacity(boxes.len());
            for (f, caption) in boxes {
                self.captions.insert(f.image.url.clone(), caption);
                found.push(f);
            }
            let next_phase = if found.is_empty() {
                Phase::Message(self.kind.none_found(&name))
            } else {
                Phase::Images(name, found)
            };
            self.set_phase(next_phase);
            self.read_sizes(cx);
            cx.notify();
            return;
        }
        if self.source == ArtSource::Steam {
            let mut record = self
                .steam_found
                .iter()
                .find(|m| m.app_id == game.id)
                .cloned()
                .unwrap_or_else(|| SteamArtMatch::from_app(game.id, game.name.clone()));
            let kind = self.kind;
            let language = irori_ui::i18n::language();
            self.set_phase(Phase::Loading(name.clone()));
            cx.notify();
            let task = irori_ui::run(cx, async move {
                let art = wiki::resolve_steam_artwork_in(record.app_id, &language).await;
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                Ok(steam_images(kind, &record))
            });
            self._task = Some(cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    let next_phase = match result {
                        Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&name)),
                        Ok(images) => {
                            let found = images
                                .into_iter()
                                .map(|image| Found {
                                    source: ArtSource::Steam,
                                    image,
                                })
                                .collect();
                            Phase::Images(name, found)
                        }
                        Err(e) => Phase::Message(format!("{e:#}").into()),
                    };
                    this.set_phase(next_phase);
                    this.read_sizes(cx);
                    cx.notify();
                })
                .ok();
            }));
            return;
        }
        if matches!(self.source, ArtSource::Igdb | ArtSource::Vndb) {
            let source = self.source;
            let images = if source == ArtSource::Igdb {
                self.igdb_found
                    .iter()
                    .find(|g| g.id == game.id)
                    .map(|g| igdb_images(self.kind, g))
            } else {
                self.vndb_found
                    .iter()
                    .find(|n| n.number() == Some(game.id))
                    .map(|n| vndb_images(self.kind, n))
            };
            let images: Vec<Found> = images
                .unwrap_or_default()
                .into_iter()
                .map(|image| Found { source, image })
                .collect();
            let next_phase = if images.is_empty() {
                Phase::Message(self.kind.none_found(&name))
            } else {
                Phase::Images(name, images)
            };
            self.set_phase(next_phase);
            self.read_sizes(cx);
            cx.notify();
            return;
        }
        let Some(key) = self.key.clone() else {
            return;
        };
        self.set_phase(Phase::Loading(name.clone()));
        cx.notify();
        let kind = self.kind;
        let task = irori_ui::run(cx, async move {
            let filter = kind.filter();
            match kind {
                ArtKind::Background => steamgrid::heroes(&key, game.id, &filter).await,
                ArtKind::Logo => steamgrid::logos(&key, game.id, &filter).await,
                ArtKind::Icon => steamgrid::icons(&key, game.id, &filter).await,
                ArtKind::Cover | ArtKind::Square | ArtKind::Wide => {
                    steamgrid::grids(&key, game.id, &filter).await
                }
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let next_phase = match result {
                    Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&name)),
                    Ok(mut images) => {
                        images.truncate(MAX_IMAGES);
                        let found = images
                            .into_iter()
                            .map(|image| Found {
                                source: ArtSource::SteamGridDb,
                                image,
                            })
                            .collect();
                        Phase::Images(name, found)
                    }
                    Err(e) => Phase::Message(format!("{e:#}").into()),
                };
                this.set_phase(next_phase);
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }
}
