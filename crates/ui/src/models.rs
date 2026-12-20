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
    AppUpdateStatus, CategoryIndex, ComponentReport, DownloadQueueSnapshot, LibrarySnapshot,
    LocalTaskSnapshot, UserData, WebDownloadSnapshot,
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
    /// Queued follow-up refresh requested while one was already in flight (`full`).
    pending_refresh: Option<bool>,
}

impl LibraryModel {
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

/// Accounts of every store and connectivity.
pub struct AccountsModel {
    pub users: BTreeMap<Runner, Option<UserInfo>>,
    /// Every account of each store with accounts, in the store's order.
    pub accounts: BTreeMap<Runner, Vec<StoreAccount>>,
    /// Stores whose saved login was refused, with the store's reason.
    pub expired: BTreeMap<Runner, String>,
    pub online: bool,
}

impl AccountsModel {
    pub fn user(&self, runner: Runner) -> Option<&UserInfo> {
        self.users.get(&runner).and_then(Option::as_ref)
    }

    /// The store's accounts (signed in, or signed out with games installed).
    pub fn accounts(&self, runner: Runner) -> &[StoreAccount] {
        self.accounts.get(&runner).map_or(&[], Vec::as_slice)
    }

    pub fn is_logged_in(&self, runner: Runner) -> bool {
        self.user(runner).is_some()
    }

    /// The store refused the saved login; the user must log in again.
    pub fn login_expired(&self, runner: Runner) -> Option<&str> {
        self.expired.get(&runner).map(String::as_str)
    }

    /// Whether the user is signed in to a store with accounts. Stores without
    /// one (added games, Steam, the ROM library, launchers) always report a
    /// local user, so they never count.
    pub fn any_logged_in(&self) -> bool {
        self.users
            .iter()
            .any(|(r, u)| r.has_account() && u.is_some())
    }

    /// Whether any store or account slot has an expired login that needs attention.
    pub fn any_expired(&self) -> bool {
        !self.expired.is_empty()
            || self
                .accounts
                .values()
                .flatten()
                .any(|a| a.expired.is_some())
    }
}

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
    /// Cache key `(art_url, art_rev)` for [`Self::local_art`].
    local_art_key: Option<(String, u64)>,
    /// In-memory thumbnail for local `file://` MPRIS artwork so players that
    /// overwrite the same temp file in place (e.g. KDE Plasma browser
    /// integration) always render the current track's cover.
    local_art: Option<Arc<gpui_kit::Image>>,
}

fn is_local_art_url(url: &str) -> bool {
    url.starts_with("file://") || std::path::Path::new(url).is_absolute()
}

fn load_local_media_art(url: &str) -> Option<Arc<gpui_kit::Image>> {
    let path = url.strip_prefix("file://").unwrap_or(url);
    let raw = std::fs::read(path).ok()?;
    let decoded = image::load_from_memory(&raw).ok()?;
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

    let current_key = entity.read(cx).local_art_key.clone();
    if current_key == desired {
        return;
    }

    let Some((url, rev)) = desired else {
        entity.update(cx, |np, cx| {
            np.local_art_key = None;
            np.local_art = None;
            cx.notify();
        });
        return;
    };

    entity.update(cx, |np, _| {
        np.local_art_key = Some((url.clone(), rev));
    });

    let load_url = url.clone();
    let job = b.spawn_blocking(move || load_local_media_art(&load_url));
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
    }
}

/// Rebuild any volatile model caches cleared for the tray before views render.
pub fn restore_volatile_caches(cx: &mut App) {
    let Some(m) = cx.try_global::<Models>().cloned() else {
        return;
    };
    if !m.library.read(cx).categories_stale {
        return;
    }
    let inputs = backend(cx).category_inputs();
    m.library.update(cx, |l, cx| {
        l.categories = crate::categories::index_for(None, &l.snapshot, &l.user, &inputs);
        l.categories_stale = false;
        cx.notify();
    });
}

type AccountsNow = (
    BTreeMap<Runner, Option<UserInfo>>,
    BTreeMap<Runner, Vec<StoreAccount>>,
);

fn accounts_now(cx: &App) -> AccountsNow {
    let b = backend(cx);
    let users = b.stores().map(|s| (s.runner(), s.user())).collect();
    let accounts = b
        .stores()
        .filter(|s| s.runner().has_account() || s.runner().has_optional_account())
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
    let mut statuses: Vec<Event> = Vec::new();
    let mut changed_game = None;

    for event in batch {
        match event {
            Event::LibraryUpdated(_) => {
                library = true;
                // Each account's game counts.
                accounts = true;
            }
            Event::GameChanged(_) => library = true,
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
            Event::WineVersionsChanged | Event::EnginesChanged => settings = true,
            // The mods tab listens on the bus itself.
            Event::ModsChanged(_) => {}
            // Services follow it; screens wait for what it unlocked.
            Event::AchievementSignal(_) => {}
            Event::AchievementsUnlocked(id) => {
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
    if library {
        let (snapshot, user, updates) = (b.library(), b.userdata.snapshot(), b.updates());
        let inputs = b.category_inputs();
        m.library.update(cx, |l, cx| {
            l.categories =
                crate::categories::index_for(Some(&l.categories), &snapshot, &user, &inputs);
            l.categories_stale = false;
            l.snapshot = snapshot;
            l.user = user;
            l.updates = updates;
            cx.notify();
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts(users: &[(Runner, bool)]) -> AccountsModel {
        let local = || UserInfo {
            account_id: "local".into(),
            display_name: "Local".into(),
        };
        AccountsModel {
            users: users
                .iter()
                .map(|&(runner, signed_in)| (runner, signed_in.then(local)))
                .collect(),
            accounts: BTreeMap::new(),
            expired: BTreeMap::new(),
            online: true,
        }
    }

    #[test]
    fn stores_without_accounts_do_not_count_as_logged_in() {
        let fresh = accounts(&[
            (Runner::Legendary, false),
            (Runner::Gog, false),
            (Runner::Steam, true),
            (Runner::Sideload, true),
            (Runner::Emulation, true),
            (Runner::Launchers, true),
        ]);
        assert!(!fresh.any_logged_in());

        let signed_in = accounts(&[(Runner::Gog, true), (Runner::Emulation, true)]);
        assert!(signed_in.any_logged_in());
    }
}
