//! Resolve only the visible game shortcuts. Neither friend identities nor
//! arbitrary presence strings are used as image URLs.
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, Task, div, linear_color_stop, linear_gradient, relative,
};
use irori_core::{GameId, GameInfo, Runner, text::title_key};
use irori_extras::wiki;
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::components::{ArtImage, art_image};

use super::{FriendsDialog, FriendsSource as Source, activity::Game, scenery::Scene};

pub(super) const MAX_TILES: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AppId {
    #[default]
    Unknown,
    Steam(u32),
    Conflict,
}

impl AppId {
    pub fn note(&mut self, app: Option<u32>) {
        if let Some(id) = app.filter(|v| *v > 0) {
            *self = match *self {
                Self::Unknown => Self::Steam(id),
                Self::Steam(old) if old == id => *self,
                _ => Self::Conflict,
            };
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Lookup {
    title: String,
    stores: Vec<Source>,
    app: AppId,
}

#[derive(Default)]
struct Pictures {
    // Wide banners have a different crop from box art.
    sources: Vec<(String, bool)>,
    catalog: Option<AppId>,
}

impl Pictures {
    fn add(&mut self, url: Option<&str>, poster: bool) {
        if let Some(url) = url.map(str::trim).filter(|s| !s.is_empty())
            && !self.sources.iter().any(|(u, _)| u == url)
        {
            self.sources.push((url.to_owned(), poster));
        }
    }

    fn library(&mut self, game: &GameInfo) {
        self.add(game.art_background.as_deref(), false);
        self.add(game.art_wide.as_deref(), false);
        self.add(game.art_cover.as_deref(), true);
        self.add(game.art_square.as_deref(), true);
    }
}

fn visible(game: &GameInfo, user: &UserData) -> bool {
    !game.store_hidden && (user.hidden.is_empty() || !user.hidden.contains(game.key_str().as_str()))
}

impl Lookup {
    fn preferred(&self, game: &GameInfo) -> bool {
        match game.runner_ref() {
            Runner::Xbox => self.stores.contains(&Source::Xbox),
            Runner::BattleNet => self.stores.contains(&Source::BattleNet),
            Runner::Steam => self.stores.contains(&Source::Steam),
            _ => false,
        }
    }

    fn remote(&self, app: AppId, search: bool) -> Option<Catalog> {
        match app {
            AppId::Steam(id) => Some(Catalog::Steam(id)),
            AppId::Unknown
                if search
                    && self
                        .stores
                        .iter()
                        .any(|s| matches!(s, Source::Xbox | Source::BattleNet))
                    && self.title.len() <= 160
                    && !self.title.contains(char::is_control)
                    && !title_key(&self.title).is_empty() =>
            {
                Some(Catalog::Title(self.title.clone()))
            }
            _ => None,
        }
    }
}

enum Catalog {
    Steam(u32),
    Title(String),
}

// Match all cards in one pass off the UI thread. A Steam ID wins even if
// the owner renamed the game locally. Avoid guessing between homonyms.
fn local_art(keys: &[Lookup], library: &LibrarySnapshot, user: &UserData) -> Vec<Pictures> {
    let mut results = Vec::with_capacity(keys.len());
    let mut wanted = Vec::new();
    for key in keys {
        let mut pictures = Pictures::default();
        let direct = match key.app {
            AppId::Steam(app) => library.get(&GameId::new(Runner::Steam, app.to_string())),
            _ => None,
        };
        if let Some(game) = direct {
            if visible(game, user) {
                pictures.library(game);
            }
        } else if key.app != AppId::Conflict {
            let name = title_key(&key.title);
            if !name.is_empty() {
                wanted.push((results.len(), key, name, None::<&GameInfo>, false));
            }
        }
        pictures.catalog = Some(key.app);
        results.push(pictures);
    }
    if wanted.is_empty() {
        return results;
    }
    for game in library.all_games().filter(|g| visible(g, user)) {
        let name = title_key(&game.title);
        for (_, key, title, found, tied) in &mut wanted {
            if *title != name || (game.runner_ref() == &Runner::Steam && key.app != AppId::Unknown)
            {
                continue;
            }
            if let Some(previous) = *found {
                match key.preferred(game).cmp(&key.preferred(previous)) {
                    std::cmp::Ordering::Less => continue,
                    std::cmp::Ordering::Equal => {
                        *tied |= !library.copies_of(&game.id()).contains(&previous.id());
                        continue;
                    }
                    std::cmp::Ordering::Greater => {}
                }
            }
            *found = Some(game);
            *tied = false;
        }
    }
    for (i, _, _, found, tied) in wanted {
        let Some(out) = results.get_mut(i) else {
            continue;
        };
        if tied {
            if out.catalog == Some(AppId::Unknown) {
                out.catalog = None;
            }
        } else if let Some(game) = found {
            out.library(game);
            if game.runner_ref() == &Runner::Steam {
                out.catalog = game
                    .app_name
                    .parse::<u32>()
                    .ok()
                    .filter(|app| *app != 0)
                    .map(AppId::Steam);
            }
        }
    }
    results
}

fn unique_match(title: &str, items: &[wiki::SteamArtMatch]) -> Option<u32> {
    let key = title_key(title);
    if key.is_empty() {
        return None;
    }
    let mut ids = items
        .iter()
        .filter(|item| title_key(&item.name) == key)
        .map(|item| item.app_id);
    let id = ids.next()?;
    if id == 0 || ids.any(|other| other != id) {
        return None;
    }
    u32::try_from(id).ok()
}

struct Tile {
    pictures: Pictures,
    task: Option<Task<()>>,
    abort: Option<tokio::task::AbortHandle>,
}

impl Drop for Tile {
    fn drop(&mut self) {
        if let Some(job) = self.abort.take() {
            job.abort();
        }
    }
}

#[derive(Default)]
pub(super) struct RailArt {
    revision: u64,
    online: bool,
    search: bool,
    language: String,
    keys: Vec<Lookup>,
    tiles: Vec<Tile>,
    local: Option<Task<()>>,
    permits: Option<Arc<tokio::sync::Semaphore>>,
}

impl RailArt {
    pub fn sync(&mut self, games: &[Game], cx: &mut Context<FriendsDialog>) {
        self.sync_batch(games.get(..MAX_TILES).unwrap_or(games), cx);
    }

    pub fn sync_roster(&mut self, games: &[Game], cx: &mut Context<FriendsDialog>) {
        // Leave headroom for a resized window and a few rows of overscan.
        // Matching is bounded even with thousands of contacts. Image and
        // catalog requests below still run only for rendered rows.
        const MAX_TITLES: usize = 32;
        self.sync_batch(games.get(..MAX_TITLES).unwrap_or(games), cx);
    }

    fn sync_batch(&mut self, games: &[Game], cx: &mut Context<FriendsDialog>) {
        let models = irori_ui::models(cx);
        let lib = models.library.read(cx);
        let backend = irori_ui::backend(cx);
        let online = backend.is_online() && !backend.is_isolated();
        let search = models.settings.read(cx).app.steam_title_match;
        let language = irori_ui::i18n::language();
        if self.revision == lib.snapshot.revision
            && self.online == online
            && self.search == search
            && self.language == language
            && games.len() == self.keys.len()
            && games
                .iter()
                .zip(&self.keys)
                .all(|(g, k)| g.title == k.title && g.stores == k.stores && g.steam == k.app)
        {
            return;
        }

        let keys: Vec<_> = games
            .iter()
            .map(|g| Lookup {
                title: g.title.clone(),
                stores: g.stores.clone(),
                app: g.steam,
            })
            .collect();
        let library = Arc::clone(&lib.snapshot);
        let user = Arc::clone(&lib.user);
        *self = Self {
            revision: library.revision,
            online,
            search,
            language,
            keys: keys.clone(),
            ..Default::default()
        };
        let job = backend.spawn_blocking(move || local_art(&keys, &library, &user));
        self.local = Some(cx.spawn(async move |view, cx| {
            if let Ok(found) = job.await {
                view.update(cx, |this, cx| {
                    this.artwork.tiles = found
                        .into_iter()
                        .map(|pictures| Tile {
                            pictures,
                            task: None,
                            abort: None,
                        })
                        .collect();
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    // This path runs once per unresolved card, only after local artwork is
    // exhausted. The existing Steam resolver also supports hashed assets.
    fn request(&mut self, i: usize, cx: &mut Context<FriendsDialog>) {
        let (Some(tile), Some(key)) = (self.tiles.get_mut(i), self.keys.get(i)) else {
            return;
        };
        let Some(app) = tile.pictures.catalog.take() else {
            return;
        };
        if !self.online {
            return;
        }
        let Some(lookup) = key.remote(app, self.search) else {
            return;
        };
        let language = self.language.clone();
        let permits = self
            .permits
            .get_or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(2)))
            .clone();
        let backend = irori_ui::backend(cx);
        let job = backend.spawn(async move {
            let _permit = permits.acquire().await.ok()?;
            let id = match lookup {
                Catalog::Steam(id) => id,
                Catalog::Title(title) => {
                    let matches = wiki::search_steam_artwork_in(&title, &language)
                        .await
                        .ok()?;
                    unique_match(&title, &matches)?
                }
            };
            Some(wiki::resolve_steam_artwork_in(u64::from(id), &language).await)
        });
        tile.abort = Some(job.abort_handle());
        tile.task = Some(cx.spawn(async move |view, cx| {
            if let Ok(Some(found)) = job.await {
                view.update(cx, |this, cx| {
                    if let Some(tile) = this.artwork.tiles.get_mut(i) {
                        tile.pictures.add(Some(&found.hero_url), false);
                        tile.pictures.add(Some(&found.header_url), false);
                        tile.pictures.add(Some(&found.cover_url), true);
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    pub fn background(
        &mut self,
        i: usize,
        width: u32,
        scene: Scene,
        cx: &mut Context<FriendsDialog>,
    ) -> AnyElement {
        if let Some(tile) = self.tiles.get(i) {
            for (url, poster) in &tile.pictures.sources {
                let width = if *poster { width.div_ceil(2) } else { width };
                match art_image(url, width, false, cx) {
                    ArtImage::Ready(image) => return banner(i, image, *poster, scene, cx),
                    ArtImage::Loading => return scene.background(),
                    ArtImage::Missing => continue,
                }
            }
            self.request(i, cx);
        }
        scene.background()
    }

    /// Look up a single visible mini row without decoding the full card.
    /// Unlike the full-size rail, an empty slot remains text-only.
    pub fn thumbnail(
        &mut self,
        title: &str,
        width: u32,
        cx: &mut Context<FriendsDialog>,
    ) -> Option<gpui_kit::Img> {
        let title = title.trim();
        let i = self.keys.iter().position(|k| {
            k.title == title
                || k.title
                    .chars()
                    .flat_map(char::to_lowercase)
                    .eq(title.chars().flat_map(char::to_lowercase))
        })?;
        for (url, _) in &self.tiles.get(i)?.pictures.sources {
            match art_image(url, width, false, cx) {
                ArtImage::Ready(image) => return Some(image),
                ArtImage::Loading => return None,
                ArtImage::Missing => continue,
            }
        }
        self.request(i, cx);
        None
    }
}

fn banner(
    index: usize,
    image: gpui_kit::Img,
    poster: bool,
    scene: Scene,
    cx: &gpui_kit::App,
) -> AnyElement {
    let radius = cx.theme().radius_lg;
    let shade = linear_gradient(
        90.,
        linear_color_stop(scene.paper, if poster { 0.51 } else { 0.24 }),
        linear_color_stop(scene.paper.opacity(0.), 0.84),
    );
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(scene.paper)
        .debug_selector(move || format!("friends-art-{index}"))
        .child(
            image
                .absolute()
                .right_0()
                .top_0()
                .h_full()
                .w(relative(if poster { 0.50 } else { 0.82 }))
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .with_loading(move || scene.background())
                .with_fallback(move || scene.background()),
        )
        .child(div().absolute().inset_0().rounded(radius).bg(shade))
        .into_any_element()
}

#[cfg(test)]
#[path = "artwork_tests.rs"]
mod tests;
