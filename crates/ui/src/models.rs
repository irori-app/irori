//! Observable mirrors of backend state. Each model is a small entity so views
//! observe only what they render: the library grid re-renders on library and
//! status changes, the settings page only on settings changes.
//!
//! One pump task receives backend events, drains everything queued, and applies
//! the batch in a single update, so a burst of events costs one render.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Task};
use irori_core::{
    AppSettings, Event, GameId, GameStatus, Notice, Runner, StatusKind, StoreAccount, UserInfo,
};
use irori_services::{
    AppUpdateStatus, ArtworkFillState, Backend, CategoryIndex, ComponentReport,
    DownloadQueueSnapshot, LibrarySnapshot, LocalTaskSnapshot, UserData, WebDownloadSnapshot,
};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::state::backend;

/// The aggregated library plus the user's own data about it.
pub struct LibraryModel {
    pub snapshot: Arc<LibrarySnapshot>,
    pub user: Arc<UserData>,
    pub updates: Arc<HashSet<GameId>>,
    /// The games and counts of every category, worked out when the library,
    /// the user data, HowLongToBeat times or the day change.
    pub categories: Arc<CategoryIndex>,
    /// True after [`clear_volatile_caches`] dropped `categories` for the tray;
    /// restored synchronously by [`restore_volatile_caches`] when the window reopens.
    categories_stale: bool,
    /// A store refresh is in progress.
    pub refreshing: bool,
    pending_refresh: Option<bool>,
    /// Per-game counter bumped on `Event::GameChanged` so open pages reload `extra_info`.
    extra_revisions: HashMap<GameId, u64>,
    achievement_revisions: HashMap<GameId, u64>,
}

impl LibraryModel {
    pub fn extra_revision(&self, id: &GameId) -> u64 {
        self.extra_revisions.get(id).copied().unwrap_or(0)
    }
    pub fn achievement_revision(&self, id: &GameId) -> u64 {
        self.achievement_revisions.get(id).copied().unwrap_or(0)
    }

    pub fn is_favourite(&self, id: &GameId) -> bool {
        self.user.favourites.contains(&id.key())
    }

    pub fn is_hidden(&self, id: &GameId) -> bool {
        self.user.hidden.contains(&id.key())
    }

    /// The user's rating of the game, from 1 to 5 stars, if rated.
    pub fn rating(&self, id: &GameId) -> Option<u8> {
        self.user.ratings.get(&id.key()).copied()
    }

    pub fn has_update(&self, id: &GameId) -> bool {
        self.updates.contains(id)
    }

    pub fn playtime_minutes(&self, id: &GameId) -> u64 {
        self.user
            .playtime
            .get(&id.key())
            .map(|p| p.total_minutes)
            .unwrap_or(0)
    }

    pub fn last_played(&self, id: &GameId) -> Option<&str> {
        self.user
            .playtime
            .get(&id.key())
            .and_then(|p| p.last_played.as_deref())
    }

    /// Manual preview video and theme music overrides for `id`, if configured.
    pub fn preview_media(&self, id: &GameId) -> (Option<&str>, Option<&str>) {
        fn clean(s: &Option<String>) -> Option<&str> {
            s.as_deref().map(str::trim).filter(|s| !s.is_empty())
        }
        self.user
            .overrides
            .get(&id.key())
            .map_or((None, None), |o| {
                (clean(&o.preview_video), clean(&o.preview_audio))
            })
    }

    /// Preferred main track filename for a game's theme music folder.
    pub fn preview_audio_main_track(&self, id: &GameId) -> Option<&str> {
        let o = self.user.overrides.get(&id.key())?;
        irori_core::game::valid_track_filename(o.preview_audio_main_track.as_deref()?)
    }

    /// The categories of both kinds the game is in, as (name, colour),
    /// pinned first.
    pub fn categories_of(&self, id: &GameId) -> Vec<(String, Option<String>)> {
        crate::categories::badges(id, &self.user, &self.categories)
    }
}

/// Live statuses (installing, playing…) of games.
#[derive(Default)]
pub struct StatusModel {
    statuses: HashMap<GameId, GameStatus>,
}

impl StatusModel {
    pub fn get(&self, id: &GameId) -> Option<&GameStatus> {
        self.statuses.get(id)
    }

    pub fn kind(&self, id: &GameId) -> Option<StatusKind> {
        self.statuses.get(id).map(|s| s.kind)
    }

    pub fn is_playing(&self, id: &GameId) -> bool {
        matches!(self.kind(id), Some(StatusKind::Playing))
    }

    pub fn all(&self) -> impl Iterator<Item = &GameStatus> {
        self.statuses.values()
    }

    pub fn playing(&self) -> impl Iterator<Item = &GameId> {
        self.statuses
            .values()
            .filter(|s| s.kind == StatusKind::Playing)
            .map(|s| &s.id)
    }
}

/// The download queue.
#[derive(Default)]
pub struct DownloadsModel {
    pub queue: DownloadQueueSnapshot,
    /// Single files: offline installers, patches, goodies.
    pub files: Vec<irori_services::FileDownload>,
    /// Direct-link and opt-in BitTorrent downloads.
    pub web: WebDownloadSnapshot,
    /// Local long-running tasks (prefix backup, restore, snapshot).
    pub local_tasks: LocalTaskSnapshot,
}

/// What the update manager knows about components.
pub struct ComponentsModel {
    pub report: Arc<ComponentReport>,
}

/// Revision bumped whenever cached news, follow/mute state, or feeds change.
#[derive(Default)]
pub struct NewsModel {
    pub revision: u64,
}

/// Live state of manual bulk, Settings backlog, or automatic new-game artwork fill.
#[derive(Default)]
pub struct ArtworkFillModel {
    pub state: ArtworkFillState,
}

mod accounts;
pub use accounts::AccountsModel;

/// Application settings snapshot.
pub struct SettingsModel {
    pub app: Arc<AppSettings>,
    /// Bumped whenever any game's settings change.
    pub game_revision: u64,
    pub last_changed_game: Option<GameId>,
}

/// Notices raised by the backend, drained by the window shell into toasts.
#[derive(Default)]
pub struct NoticeModel {
    pending: VecDeque<Notice>,
}

impl NoticeModel {
    pub fn drain(&mut self) -> Vec<Notice> {
        self.pending.drain(..).collect()
    }

    pub fn push(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.pending.push_back(notice);
        cx.notify();
    }
}

/// New versions of Irori itself.
pub struct AppUpdateModel {
    pub status: AppUpdateStatus,
    /// Starting the helper process that swaps in a staged update before quitting.
    pub restarting: bool,
}

/// A game session that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitedGame {
    pub id: GameId,
    pub seconds: u64,
    /// It failed to start: it exited with an error within seconds, unasked.
    pub crashed: bool,
    pub exit_code: Option<i32>,
}

/// Game sessions that ended, for "minimize on launch" restore and help after
/// a failed start. Drained by the shell.
#[derive(Default)]
pub struct SessionModel {
    pub exited: VecDeque<ExitedGame>,
}

/// Active system media player snapshot (MPRIS / SMTC + `ytm-rs`).
#[derive(Default)]
pub struct NowPlayingModel {
    pub state: irori_services::now_playing::NowPlayingState,
    local_art_key: Option<(String, u64)>,
    local_art: Option<Arc<gpui_kit::Image>>,
}

fn is_local_art_url(url: &str) -> bool {
    url.starts_with("file://") || std::path::Path::new(url).is_absolute()
}

fn decode_local_media_art(raw: &[u8]) -> Option<Arc<gpui_kit::Image>> {
    let decoded = image::load_from_memory(raw).ok()?;
    let thumb = decoded.thumbnail(128, 128).to_rgb8();
    let mut out = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut out);
    thumb.write_to(&mut cursor, image::ImageFormat::Jpeg).ok()?;
    Some(Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Jpeg,
        out,
    )))
}

fn sync_now_playing_local_art(
    b: &irori_services::Backend,
    entity: &Entity<NowPlayingModel>,
    cx: &mut App,
) {
    let desired = entity
        .read(cx)
        .state
        .active_player()
        .and_then(|p| p.art_url.as_deref().map(|u| (u.to_string(), p.art_rev)))
        .filter(|(url, _)| is_local_art_url(url));
    if entity.read(cx).local_art_key == desired {
        return;
    }
    let Some((url, rev)) = desired else {
        entity.update(cx, |np, cx| {
            (np.local_art_key, np.local_art) = (None, None);
            cx.notify();
        });
        return;
    };
    entity.update(cx, |np, _| np.local_art_key = Some((url.clone(), rev)));
    let path = url.strip_prefix("file://").unwrap_or(&url).to_string();
    let b_decode = b.clone();
    let job = b.spawn(async move {
        let raw = tokio::fs::read(&path).await.ok()?;
        b_decode
            .spawn_blocking(move || decode_local_media_art(&raw))
            .await
            .ok()
            .flatten()
    });
    let entity = entity.clone();
    cx.spawn(async move |cx| {
        let loaded = job.await.ok().flatten();
        cx.update(|cx| {
            entity.update(cx, |np, cx| {
                if np.local_art_key.as_ref() == Some(&(url, rev)) {
                    np.local_art = loaded;
                    cx.notify();
                }
            });
        });
    })
    .detach();
}

/// Renderable artwork for the active system media player: fresh in-memory
/// thumbnail for local `file://` files or cached [`crate::components::art_img`]
/// for remote URLs.
pub fn now_playing_art_img(width: u32, cx: &mut App) -> Option<gpui_kit::Img> {
    let (url, local_img) = {
        let np = models(cx).now_playing.read(cx);
        let url = np.state.active_player()?.art_url.clone()?;
        (url, np.local_art.clone())
    };
    if is_local_art_url(&url) {
        return local_img.map(gpui_kit::img);
    }
    crate::components::art_img(&url, width, false, cx)
}

/// Handles to every model, installed as a global.
#[derive(Clone)]
pub struct Models {
    pub library: Entity<LibraryModel>,
    pub statuses: Entity<StatusModel>,
    pub downloads: Entity<DownloadsModel>,
    pub accounts: Entity<AccountsModel>,
    pub settings: Entity<SettingsModel>,
    pub notices: Entity<NoticeModel>,
    pub sessions: Entity<SessionModel>,
    pub app_update: Entity<AppUpdateModel>,
    pub components: Entity<ComponentsModel>,
    pub news: Entity<NewsModel>,
    pub now_playing: Entity<NowPlayingModel>,
    pub artwork_fill: Entity<ArtworkFillModel>,
}

impl Global for Models {}

/// The model handles. Panics if called before [`crate::init`].
pub fn models(cx: &App) -> &Models {
    cx.global::<Models>()
}

/// Clear volatile UI-global caches that survive after the main window closes
/// to the system tray (art lookup maps, glass backdrop cache, tinted SVG asset
/// caches, prepared rich-text caches, and derived library category index).
pub fn clear_volatile_caches(cx: &mut App) {
    crate::i18n::clear_thread_cache();
    crate::art::clear_art_store_cache(cx);
    crate::surface::clear_backdrop_cache(cx);
    crate::components::clear_wordmark_cache(cx);
    crate::components::clear_system_logo_cache(cx);
    crate::rich_text::clear_caches();
    crate::rich_text::clear_image_caches(cx);
    if let Some(m) = cx.try_global::<Models>().cloned() {
        m.library.update(cx, |l, _| {
            l.categories = Arc::new(CategoryIndex::default());
            l.categories_stale = true;
        });
        m.now_playing.update(cx, |np, _| {
            np.local_art_key = None;
            np.local_art = None;
        });
    }
}

/// Rebuild any volatile model caches cleared for the tray before views render.
pub fn restore_volatile_caches(cx: &mut App) {
    let Some(m) = cx.try_global::<Models>().cloned() else {
        return;
    };
    let b = backend(cx);
    if m.library.read(cx).categories_stale {
        let inputs = b.category_inputs();
        m.library.update(cx, |l, cx| {
            l.categories = crate::categories::index_for(None, &l.snapshot, &l.user, &inputs);
            l.categories_stale = false;
            cx.notify();
        });
    }
    sync_now_playing_local_art(&b, &m.now_playing, cx);
}

type AccountsNow = (
    BTreeMap<Runner, Option<UserInfo>>,
    BTreeMap<Runner, Vec<StoreAccount>>,
);

fn accounts_now(cx: &App) -> AccountsNow {
    let b = backend(cx);
    let stores = b.stores();
    let users = stores.iter().map(|s| (s.runner(), s.user())).collect();
    let accounts = stores
        .iter()
        .filter(|s| {
            let caps = s.descriptor().capabilities;
            caps.has_account || caps.optional_account
        })
        .map(|s| (s.runner(), s.accounts()))
        .collect();
    (users, accounts)
}

pub(crate) fn install(cx: &mut App) {
    let b = backend(cx);
    let (snapshot, user) = (b.library(), b.userdata.snapshot());
    let categories = crate::categories::index_for(None, &snapshot, &user, &b.category_inputs());
    let library = cx.new(|_| LibraryModel {
        snapshot,
        user,
        updates: b.updates(),
        categories,
        categories_stale: false,
        refreshing: false,
        pending_refresh: None,
        extra_revisions: HashMap::new(),
        achievement_revisions: HashMap::new(),
    });
    let statuses = cx.new(|_| StatusModel {
        statuses: b
            .statuses
            .all()
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect(),
    });
    let downloads = cx.new(|_| DownloadsModel {
        queue: b.downloads(),
        files: b.file_downloads(),
        web: b.web_downloads(),
        local_tasks: b.local_tasks(),
    });
    let (users, accounts) = accounts_now(cx);
    let accounts = cx.new(|_| AccountsModel {
        users,
        accounts,
        expired: b.expired_logins(),
        online: b.is_online(),
    });
    let settings = cx.new(|_| SettingsModel {
        app: b.settings.app(),
        game_revision: 0,
        last_changed_game: None,
    });
    let notices = cx.new(|_| NoticeModel::default());
    let sessions = cx.new(|_| SessionModel::default());
    let app_update = cx.new(|_| AppUpdateModel {
        status: b.app_update(),
        restarting: false,
    });
    let components = cx.new(|_| ComponentsModel {
        report: b.component_updates(),
    });
    let news = cx.new(|_| NewsModel::default());
    let now_playing = cx.new(|_| NowPlayingModel {
        state: b.now_playing(),
        local_art_key: None,
        local_art: None,
    });
    let artwork_fill = cx.new(|_| ArtworkFillModel {
        state: b.artwork_fill_state(),
    });
    cx.set_global(Models {
        library,
        statuses,
        downloads,
        accounts,
        settings,
        notices,
        sessions,
        app_update,
        components,
        news,
        now_playing: now_playing.clone(),
        artwork_fill,
    });
    sync_now_playing_local_art(&b, &now_playing, cx);
    spawn_pump(cx);
}

// Keep the subscription tied to this app. Reinitialization or shutdown
// cancels the receiver instead of leaving a detached task on an old model set.
struct EventPump {
    _task: Task<()>,
}

impl Global for EventPump {}

fn spawn_pump(cx: &mut App) {
    let mut rx = backend(cx).subscribe();
    backend(cx).bus.ui_listening();
    let task = cx.spawn(async move |cx| {
        loop {
            let mut batch = Vec::with_capacity(16);
            let mut resync = false;
            match rx.recv().await {
                Ok(e) => batch.push(e),
                Err(RecvError::Lagged(_)) => resync = true,
                Err(RecvError::Closed) => break,
            }
            loop {
                match rx.try_recv() {
                    Ok(e) => batch.push(e),
                    Err(TryRecvError::Lagged(_)) => resync = true,
                    Err(_) => break,
                }
            }
            cx.update(|cx| apply(batch, resync, cx));
        }
    });
    cx.set_global(EventPump { _task: task });
}

/// Apply a batch of events, notifying each affected model once.
fn apply(batch: Vec<Event>, resync: bool, cx: &mut App) {
    let b = backend(cx);
    let m = models(cx).clone();
    let mut library = resync;
    let mut downloads = resync;
    let mut accounts = resync;
    let mut settings = resync;
    let mut app_update = resync;
    let mut components = resync;
    let mut news = false;
    let mut now_playing = resync;
    let mut artwork_fill = resync;
    let mut statuses: Vec<Event> = Vec::new();
    let mut changed_games: Vec<GameId> = Vec::new();
    let mut changed_game = None;

    for event in batch {
        let progress_only = matches!(&event, Event::AchievementProgressChanged(_));
        match event {
            Event::LibraryUpdated(_) => {
                library = true;
                accounts = true;
            }
            Event::GameChanged(id) => {
                library = true;
                changed_games.push(id);
            }
            Event::LibraryChanged(Runner::Emulation) => library = true,
            Event::LibraryChanged(_) => {}
            Event::Status(_) | Event::StatusCleared(_) => statuses.push(event),
            Event::AccountChanged(_) => {
                accounts = true;
            }
            Event::DownloadQueueChanged | Event::LocalTasksChanged => downloads = true,
            Event::SettingsChanged => {
                settings = true;
                library = true;
                // Announcing follows the setting.
                app_update = true;
            }
            Event::AppUpdateChanged => app_update = true,
            // The Sunshine panel follows the settings model.
            Event::SunshineChanged => settings = true,
            Event::ComponentUpdatesChanged => components = true,
            Event::NewsChanged => news = true,
            Event::NowPlayingChanged => now_playing = true,
            Event::ArtworkFillChanged => artwork_fill = true,
            // Handled directly by backend services and Big Picture system hub subscribers.
            Event::SystemSuspending | Event::SystemResumed => {}
            Event::GameSettingsChanged(id) => changed_game = Some(id),
            Event::Connectivity(online) => {
                m.accounts.update(cx, |a, cx| {
                    a.online = online;
                    cx.notify();
                });
            }
            Event::Notice(n) => {
                crate::system_notify::notice(&n, cx);
                m.notices.update(cx, |model, cx| model.push(n, cx));
            }
            Event::GameExited {
                id,
                seconds,
                crashed,
                exit_code,
            } => {
                if crashed && let Some(game) = b.game(&id) {
                    crate::system_notify::failed_start(&id, &game.title, cx);
                }
                m.sessions.update(cx, |s, cx| {
                    s.exited.push_back(ExitedGame {
                        id,
                        seconds,
                        crashed,
                        exit_code,
                    });
                    cx.notify();
                });
            }
            Event::WineVersionsChanged | Event::PrefixesChanged | Event::EnginesChanged => {
                settings = true;
            }
            // The mods tab listens on the bus itself.
            Event::ModsChanged(_) | Event::ModToolFinished { .. } => {}
            // Services follow it; screens wait for what it unlocked.
            Event::AchievementSignal(_) => {}
            Event::AchievementProgressChanged(id) | Event::AchievementsUnlocked(id) => {
                m.library.update(cx, |l, cx| {
                    let rev = l.achievement_revisions.entry(id.clone()).or_insert(0);
                    *rev = rev.wrapping_add(1);
                    cx.notify();
                });
                if progress_only {
                    continue;
                }
                let unlocks = b.take_live_unlocks(&id);
                if !unlocks.is_empty()
                    && !crate::hooks::show_unlocks(id.clone(), unlocks.clone(), cx)
                {
                    // Nothing can show over the game: a notice, on the
                    // desktop while Irori is in the background.
                    let title = b.game(&id).map(|g| g.title.clone()).unwrap_or_default();
                    let fresh: Vec<&irori_core::Achievement> = unlocks.iter().collect();
                    if let Some(n) = irori_services::unlock_notice(&id, &title, &fresh) {
                        crate::system_notify::notice(&n, cx);
                        m.notices.update(cx, |model, cx| model.push(n, cx));
                    }
                }
            }
        }
    }

    apply_status_updates(&b, &m, resync, statuses, cx);
    if library {
        apply_library_update(&b, &m, changed_games, cx);
    }
    if components {
        let report = b.component_updates();
        m.components.update(cx, |c, cx| {
            c.report = report;
            cx.notify();
        });
    }
    if news {
        m.news.update(cx, |n, cx| {
            n.revision = n.revision.wrapping_add(1);
            cx.notify();
        });
    }
    if now_playing {
        let state = b.now_playing();
        m.now_playing.update(cx, |np, cx| {
            if np.state != state {
                np.state = state;
                cx.notify();
            }
        });
        sync_now_playing_local_art(&b, &m.now_playing, cx);
    }
    if artwork_fill {
        let state = b.artwork_fill_state();
        m.artwork_fill.update(cx, |af, cx| {
            if af.state != state {
                af.state = state;
                cx.notify();
            }
        });
    }
    if app_update {
        let status = b.app_update();
        m.app_update.update(cx, |u, cx| {
            if u.status != status {
                u.status = status;
                cx.notify();
            }
        });
    }
    if downloads {
        let (queue, files, web, local_tasks) = (
            b.downloads(),
            b.file_downloads(),
            b.web_downloads(),
            b.local_tasks(),
        );
        m.downloads.update(cx, |d, cx| {
            d.queue = queue;
            d.files = files;
            d.web = web;
            d.local_tasks = local_tasks;
            cx.notify();
        });
    }
    if accounts {
        let (users, accounts) = accounts_now(cx);
        let expired = b.expired_logins();
        m.accounts.update(cx, |a, cx| {
            if a.users != users || a.accounts != accounts || a.expired != expired {
                a.users = users;
                a.accounts = accounts;
                a.expired = expired;
                cx.notify();
            }
        });
    }
    if settings || changed_game.is_some() {
        let app = b.settings.app();
        m.settings.update(cx, |s, cx| {
            s.app = app;
            if changed_game.is_some() {
                s.game_revision += 1;
                s.last_changed_game = changed_game;
            }
            cx.notify();
        });
    }
}

/// Whether the user asked Irori to work offline (`iroriNetworkMode`).
pub fn working_offline(cx: &App) -> bool {
    models(cx).settings.read(cx).app.network_mode == irori_core::net::NetworkMode::Offline
}

/// Work offline, or follow the connection again. Writing the setting is a
/// file write, so it runs off the UI thread.
pub fn set_working_offline(offline: bool, cx: &mut App) {
    let b = backend(cx);
    let setter = b.clone();
    // Detached: the settings event tells every view once it is written.
    drop(b.spawn_blocking(move || setter.set_working_offline(offline)));
}

/// Whether Viewer mode is active (`iroriUi.viewerMode`), hiding launch,
/// install, update, repair, uninstall, and shortcut actions across the UI.
pub fn viewer_mode(cx: &App) -> bool {
    models(cx).settings.read(cx).app.ui.viewer_mode
}

/// Turn Viewer mode on or off. Writing the setting is a file write, so it
/// runs off the UI thread.
pub fn set_viewer_mode(enabled: bool, cx: &mut App) {
    let b = backend(cx);
    let setter = b.clone();
    // Detached: the settings event tells every view once it is written.
    drop(b.spawn_blocking(move || {
        setter
            .settings
            .update_app(|app| app.ui.viewer_mode = enabled)
    }));
}

/// Mark the library as refreshing while `refresh_all` runs.
pub fn refresh_library(full: bool, cx: &mut App) {
    let m = models(cx).library.clone();
    if m.read(cx).refreshing {
        m.update(cx, |l, _| {
            l.pending_refresh = Some(l.pending_refresh.unwrap_or(false) || full);
        });
        return;
    }
    m.update(cx, |l, cx| {
        l.refreshing = true;
        cx.notify();
    });
    let b = backend(cx);
    let task = crate::state::run_infallible(cx, async move { b.refresh_all(full).await });
    cx.spawn(async move |cx| {
        task.await;
        let next = m.update(cx, |l, cx| {
            l.refreshing = false;
            cx.notify();
            l.pending_refresh.take()
        });
        if let Some(next_full) = next {
            cx.update(|cx| refresh_library(next_full, cx));
        }
    })
    .detach();
}

fn apply_status_updates(b: &Backend, m: &Models, resync: bool, statuses: Vec<Event>, cx: &mut App) {
    if resync {
        let all = b.statuses.all();
        m.statuses.update(cx, |s, cx| {
            s.statuses = all.into_iter().map(|s| (s.id.clone(), s)).collect();
            cx.notify();
        });
    } else if !statuses.is_empty() {
        m.statuses.update(cx, |s, cx| {
            for e in statuses {
                match e {
                    Event::Status(st) => {
                        s.statuses.insert(st.id.clone(), st);
                    }
                    Event::StatusCleared(id) => {
                        s.statuses.remove(&id);
                    }
                    _ => {}
                }
            }
            cx.notify();
        });
    }
}

fn apply_library_update(b: &Backend, m: &Models, changed_games: Vec<GameId>, cx: &mut App) {
    let (snapshot, user, updates) = (b.library(), b.userdata.snapshot(), b.updates());
    let inputs = b.category_inputs();
    m.library.update(cx, |l, cx| {
        l.categories = crate::categories::index_for(Some(&l.categories), &snapshot, &user, &inputs);
        l.categories_stale = false;
        l.snapshot = snapshot;
        l.user = user;
        l.updates = updates;
        for id in changed_games {
            let rev = l.extra_revisions.entry(id).or_insert(0);
            *rev = rev.wrapping_add(1);
        }
        cx.notify();
    });
}

#[cfg(test)]
mod tests;
