//! Desktop notifications for what happens while Irori is not in front: a
//! download finished or failed, a game failed to start, a store needs logging
//! in again, updates came out. While Irori's window is active its own toasts
//! are enough.
//!
//! A notification about a game shows its art inside the notification; the
//! app icon stays Irori's. The art is read or made off the UI thread, and a
//! notification whose picture is late shows without it. Notifications about
//! the same thing share a tag, so a newer one replaces the older: one per
//! game for its install, one per store account, and one for finished
//! downloads, which tells several as one until Irori comes to the front.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{
    App, BorrowAppContext as _, Global, SharedString, SystemNotification, SystemNotificationAction,
    SystemNotificationStyle,
};
use irori_core::{GameId, Notice, UpdateRequest};

use crate::i18n::{t, t_args};
use crate::nav::Route;

mod look;
use look::Button;

/// Identity Irori's notifications are shown under on macOS and Windows.
/// Matches the macOS bundle id in `packaging/package.py` and the Windows
/// `AppUserModelID` in `packaging/windows/irori.iss`.
#[cfg(not(target_os = "linux"))]
const APP_ID: &str = "app.irori.Irori";
/// Desktop file ID and icon name for Linux installs (`app.irori.Irori.desktop`
/// and `app.irori.Irori.svg`), matching `$FLATPAK_ID`.
#[cfg(any(target_os = "linux", test))]
const LINUX_DESKTOP_ID: &str = "app.irori.Irori";
/// Notifications whose click target is remembered.
const REMEMBERED: usize = 32;
/// Finished downloads named in the notification that tells several.
const NAMED_DOWNLOADS: usize = 3;
/// Width of the art in a notification: a small square beside the text on
/// Linux, a banner under it on Windows.
#[cfg(not(windows))]
const ART_WIDTH: u32 = 160;
#[cfg(windows)]
const ART_WIDTH: u32 = 480;
/// The square the art is fitted in: twice the 48 px box KDE Plasma draws it
/// in, so HiDPI screens show it 1:1 and others halve it smoothly. Windows
/// shows the wide banner as it is.
#[cfg(not(windows))]
const ART_FIT: Option<u32> = Some(irori_services::art_cache::paths::NOTIFICATION_FIT_SIZE);
#[cfg(windows)]
const ART_FIT: Option<u32> = None;

type OpenFn = Rc<dyn Fn(Option<Route>, &mut App)>;
type PlayFn = Rc<dyn Fn(GameId, &mut App)>;

/// Where a click on a notification, or on one of its buttons, leads.
#[derive(Clone, Default)]
struct Click {
    /// The page a click on the notification opens.
    route: Option<Route>,
    game: Option<GameId>,
    /// The log View logs opens.
    logs: Option<Route>,
    /// The saved screenshot or clip Open and Show in folder are about.
    file: Option<PathBuf>,
    /// Open `Stores > Deals > Wishlist` when clicked (Deals price alert).
    deals_wishlist: bool,
}

/// A notification posted, and where its clicks lead.
struct Target {
    tag: SharedString,
    click: Click,
    /// Bumped on every post of the tag: a post waiting for its picture
    /// shows only if no newer one took its tag meanwhile.
    seq: u64,
}

#[derive(Default)]
struct SystemNotices {
    next: u64,
    /// Newest last.
    targets: VecDeque<Target>,
    /// Downloads finished since Irori was last in front, newest last.
    finished: Vec<(GameId, String)>,
}

impl Global for SystemNotices {}

struct Callbacks {
    open: OpenFn,
    play: PlayFn,
}

impl Global for Callbacks {}

/// A notification ready to post, once its art is known.
struct Post {
    tag: SharedString,
    title: SharedString,
    body: SharedString,
    click: Click,
    buttons: Vec<Button>,
    category: Option<&'static str>,
    low_priority: bool,
    sound: bool,
    art: Option<String>,
}

#[cfg(any(target_os = "linux", test))]
fn linux_app_id(flatpak_id: Option<&str>) -> Cow<'static, str> {
    match flatpak_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => Cow::Owned(id.to_owned()),
        None => Cow::Borrowed(LINUX_DESKTOP_ID),
    }
}

fn app_id() -> Cow<'static, str> {
    #[cfg(target_os = "linux")]
    {
        linux_app_id(std::env::var("FLATPAK_ID").ok().as_deref())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Cow::Borrowed(APP_ID)
    }
}

/// Register Irori with the desktop's notification service. `open` brings the
/// window forward (reopening it from the tray) and shows the page, if any,
/// when a notification is clicked; `play` starts a game from its Play button.
pub fn install(
    open: impl Fn(Option<Route>, &mut App) + 'static,
    play: impl Fn(GameId, &mut App) + 'static,
    cx: &mut App,
) {
    let id = app_id();
    cx.set_app_identity(&id, "Irori");
    cx.set_global(SystemNotices::default());
    cx.set_global(Callbacks {
        open: Rc::new(open),
        play: Rc::new(play),
    });
    cx.on_system_notification_response(|response, cx| {
        let Some(click) = cx.try_global::<SystemNotices>().and_then(|n| {
            n.targets
                .iter()
                .find(|t| t.tag == response.tag)
                .map(|t| t.click.clone())
        }) else {
            return;
        };
        let button = response.action_id.as_deref().and_then(Button::from_id);
        respond(button, click, cx);
    });
}

fn respond(button: Option<Button>, click: Click, cx: &mut App) {
    let Some(callbacks) = cx.try_global::<Callbacks>() else {
        return;
    };
    let (open, play) = (callbacks.open.clone(), callbacks.play.clone());
    let Click {
        route,
        game,
        logs,
        file,
        deals_wishlist,
    } = click;
    if deals_wishlist {
        crate::deals_steam_hooks::open_deals_wishlist(cx);
    }
    match (button, game) {
        (Some(Button::Play), Some(id)) if can_act(cx) => play(id, cx),
        (Some(Button::GamePage), Some(id)) => open(Some(Route::Game(id)), cx),
        (Some(Button::ViewLogs), _) if logs.is_some() => open(logs, cx),
        (Some(Button::Open), _) => match file {
            Some(file) => cx.open_with_system(&file),
            None => open(route, cx),
        },
        (Some(Button::ShowInFolder), _) => match file {
            Some(file) => cx.reveal_path(&file),
            None => open(route, cx),
        },
        (Some(Button::Retry), Some(id)) if can_act(cx) => {
            if let Some(b) = crate::state::try_backend(cx) {
                let worker = b.clone();
                drop(b.spawn_blocking(move || {
                    worker.retry_download(&id);
                }));
            }
        }
        (Some(Button::Update), Some(id)) if can_act(cx) => {
            if let Some(b) = crate::state::try_backend(cx) {
                let worker = b.clone();
                drop(b.spawn_blocking(move || {
                    let title = worker
                        .game(&id)
                        .map_or_else(|| id.app_name.to_string(), |g| g.title.clone());
                    worker.enqueue_update(id, title, UpdateRequest::default());
                }));
            }
        }
        (Some(Button::LogIn), _) => open(Some(Route::Stores), cx),
        _ => open(route, cx),
    }
}

/// Irori's window came to the front: finished downloads already seen are
/// no longer told again in the next notification.
pub fn came_to_front(cx: &mut App) {
    if cx.has_global::<SystemNotices>() {
        cx.update_global::<SystemNotices, _>(|n, _| n.finished.clear());
    }
}

/// The title and message of a notice in the interface language.
pub fn notice_text(n: &Notice) -> (SharedString, Option<SharedString>) {
    let args: Vec<(&str, &str)> = n.args.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let title = match n.title_key {
        Some(key) => t_args(key, &args),
        None => SharedString::from(n.title.clone()),
    };
    let message = match (n.message_key, &n.message) {
        (Some(key), _) => Some(t_args(key, &args)),
        (None, Some(m)) => Some(SharedString::from(m.clone())),
        (None, None) => None,
    };
    (title, message)
}

/// Whether Irori is in the background: no window of it is active.
fn in_background(cx: &App) -> bool {
    cx.active_window().is_none()
}

/// True when `notice` is a Deals wishlist price alert.
pub fn is_deals_price_alert(notice: &Notice) -> bool {
    notice.title_key == Some("shell.notice.deals_price_alert_title")
}

/// The page a click on `notice` opens: its game, or Stores for a notice
/// about a store account or Deals price alert.
pub fn notice_route(notice: &Notice) -> Option<Route> {
    if is_deals_price_alert(notice) {
        return Some(Route::Stores);
    }
    match (&notice.game, &notice.account) {
        (Some(id), _) => Some(Route::Game(id.clone())),
        (None, Some(_)) => Some(Route::Stores),
        (None, None) => None,
    }
}

fn emoji_on(cx: &App) -> bool {
    crate::state::try_backend(cx).is_none_or(|b| b.settings.app().notification_emoji)
}

fn popup_time(_cx: &App) -> irori_core::settings::NotificationTime {
    irori_core::settings::NotificationTime::Seconds15
}

fn can_act(cx: &App) -> bool {
    !crate::models::viewer_mode(cx)
}

/// The art shown in a notification about `id`.
fn art_url(id: &GameId, cx: &App) -> Option<String> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let game = crate::state::try_backend(cx)?.game(id)?;
    let url = if cfg!(windows) {
        game.wide_cover_art()
    } else {
        [
            game.art_square.as_deref(),
            game.cover_art(),
            game.art_icon.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
    };
    url.map(str::to_owned)
}

/// What happened to the game, in a few words.
fn status_text(status: look::Status, notice: &Notice) -> SharedString {
    use look::Status;
    match status {
        Status::Installed => t("ui.notify.status_installed"),
        Status::Updated => t("ui.notify.status_updated"),
        Status::Repaired => t("ui.notify.status_repaired"),
        Status::DownloadFailed => t("ui.notify.status_download_failed"),
        Status::InstallFailed => t("ui.notify.status_install_failed"),
        Status::UpdateAvailable => t("ui.notify.status_update_available"),
        Status::AchievementUnlocked => t("ui.notify.status_achievement_unlocked"),
        Status::AchievementsUnlocked => {
            let count = notice
                .args
                .iter()
                .find(|(k, _)| *k == "count")
                .map_or("", |(_, v)| v.as_str());
            t_args(
                "ui.notify.status_achievements_unlocked",
                &[("count", count)],
            )
        }
        Status::ScreenshotSaved => t("ui.notify.status_screenshot_saved"),
        Status::ClipSaved => t("ui.notify.status_clip_saved"),
    }
}

/// The body of a notification titled with a game's name: the symbol, what
/// happened, then the notice's own detail when it has one.
fn status_line(glyph: Option<&str>, status: &str, detail: &str) -> String {
    let line = if detail.is_empty() {
        status.to_owned()
    } else {
        t_args(
            "ui.notify.status_detail",
            &[("status", status), ("detail", detail)],
        )
        .to_string()
    };
    look::with_glyph(glyph, &line)
}

fn finished_downloads_text(finished: &[(GameId, String)]) -> SharedString {
    let names: Vec<&str> = finished
        .iter()
        .rev()
        .take(NAMED_DOWNLOADS)
        .map(|(_, title)| title.as_str())
        .collect();
    let titles = names.join(", ");
    let more = finished.len().saturating_sub(NAMED_DOWNLOADS);
    if more == 0 {
        t_args("ui.notify.ready_to_play_list", &[("titles", &titles)])
    } else {
        t_args(
            "ui.notify.ready_to_play_list_more",
            &[("titles", &titles), ("more", &more.to_string())],
        )
    }
}

/// Show `notice` on the desktop when Irori is in the background.
pub(crate) fn notice(notice: &Notice, cx: &mut App) {
    if !in_background(cx) {
        return;
    }
    let (title, message) = notice_text(notice);
    let glyph = look::glyph(notice).filter(|_| emoji_on(cx));
    let file = look::saved_file(notice);
    // A saved screenshot or clip is named by its file; Show in folder finds it.
    let detail = match file.as_deref().and_then(|f| f.file_name()) {
        Some(name) => name.to_string_lossy().into_owned(),
        None => look::short_body(message.as_deref().unwrap_or_default()),
    };
    // A notice about one game is titled with its name, which desktops show
    // in bold, and says what happened in the body.
    let (title, body) = match look::status(notice) {
        Some((status, game)) => (
            game.to_owned(),
            status_line(glyph, &status_text(status, notice), &detail),
        ),
        None => (look::with_glyph(glyph, &title), detail),
    };
    let mut post = Post {
        tag: look::tag(notice)
            .map(SharedString::from)
            .unwrap_or_default(),
        title: title.into(),
        body: body.into(),
        click: Click {
            route: notice_route(notice),
            game: notice.game.clone(),
            logs: look::is_failed_download(notice)
                .then(|| Route::Settings(SharedString::from("logs"))),
            file,
            deals_wishlist: is_deals_price_alert(notice),
        },
        buttons: look::buttons(notice, can_act(cx)),
        category: look::category(notice),
        low_priority: look::low_priority(notice),
        sound: look::is_finished_download(notice),
        art: notice.game.as_ref().and_then(|id| art_url(id, cx)),
    };
    if look::is_finished_download(notice)
        && let Some(id) = notice.game.clone()
        && cx.has_global::<SystemNotices>()
    {
        let game_title = notice
            .args
            .iter()
            .find(|(k, _)| *k == "title")
            .map_or_else(|| notice.title.clone(), |(_, v)| v.clone());
        let grouped_body = cx.update_global::<SystemNotices, _>(|n, _| {
            n.finished.retain(|(f, _)| f != &id);
            n.finished.push((id, game_title));
            (n.finished.len() > 1).then(|| finished_downloads_text(&n.finished))
        });
        if let Some(body) = grouped_body {
            let glyph = Some("✅").filter(|_| emoji_on(cx));
            post.title = look::with_glyph(glyph, &t("shell.notice.downloads_finished")).into();
            post.body = body;
            post.click = Click {
                route: Some(Route::Downloads),
                ..Click::default()
            };
            post.buttons.clear();
            post.art = None;
        }
    }
    show(post, cx);
}

/// Coalesce all Steam messages under one anonymous tag. The notification
/// carries neither a message body nor an account or contact identifier.
pub fn friends(body: SharedString, cx: &mut App) {
    show(
        Post {
            tag: "irori-friends".into(),
            title: t("manage.friends.title"),
            body,
            click: Click {
                route: Some(Route::Friends),
                ..Click::default()
            },
            buttons: Vec::new(),
            category: Some("im.received"),
            low_priority: false,
            sound: false,
            art: None,
        },
        cx,
    );
}

/// The log of a game's launches, in its settings; Steam games have none of
/// their own there, so Irori's log stands in.
fn game_log_route(id: &GameId) -> Route {
    if id.runner == irori_core::Runner::Steam {
        Route::Settings(SharedString::from("logs"))
    } else {
        Route::GameSettings(id.clone(), SharedString::from("log"))
    }
}

/// Tell the user a game failed to start, when Irori is in the background.
pub(crate) fn failed_start(id: &GameId, title: &str, cx: &mut App) {
    if !in_background(cx) {
        return;
    }
    let glyph = Some("❌").filter(|_| emoji_on(cx));
    show(
        Post {
            tag: format!("irori-game-{id}").into(),
            title: title.to_owned().into(),
            body: status_line(
                glyph,
                &t("ui.notify.status_failed_start"),
                &t("ui.notify.failed_start_body"),
            )
            .into(),
            click: Click {
                route: Some(Route::Game(id.clone())),
                game: Some(id.clone()),
                logs: Some(game_log_route(id)),
                file: None,
                deals_wishlist: false,
            },
            buttons: vec![Button::ViewLogs],
            category: None,
            low_priority: false,
            sound: false,
            art: art_url(id, cx),
        },
        cx,
    );
}

/// Remember what the notification's clicks do, then post it: at once, or
/// once its art is ready.
fn show(mut post: Post, cx: &mut App) {
    if !cx.has_global::<SystemNotices>() {
        return;
    }
    let seq = cx.update_global::<SystemNotices, _>(|n, _| {
        n.next += 1;
        if post.tag.is_empty() {
            post.tag = format!("irori-{}", n.next).into();
        }
        n.targets.retain(|t| t.tag != post.tag);
        n.targets.push_back(Target {
            tag: post.tag.clone(),
            click: post.click.clone(),
            seq: n.next,
        });
        while n.targets.len() > REMEMBERED {
            n.targets.pop_front();
        }
        n.next
    });
    let Some(url) = post.art.take() else {
        deliver(post, None, cx);
        return;
    };
    let thumb = crate::art::notification_thumb(&url, ART_WIDTH, ART_FIT, cx);
    cx.spawn(async move |cx| {
        let image = thumb.await;
        cx.update(|cx| {
            let current = cx
                .try_global::<SystemNotices>()
                .and_then(|n| n.targets.iter().find(|t| t.tag == post.tag))
                .is_some_and(|t| t.seq == seq);
            if current && in_background(cx) {
                deliver(post, image, cx);
            }
        });
    })
    .detach();
}

fn deliver(post: Post, image: Option<PathBuf>, cx: &mut App) {
    let actions = post
        .buttons
        .iter()
        .map(|b| SystemNotificationAction {
            id: b.id().into(),
            label: match b {
                Button::Play => t("ui.notify.action_play"),
                Button::GamePage => t("ui.notify.action_game_page"),
                Button::Retry => t("ui.notify.action_retry"),
                Button::Update => t("ui.notify.action_update"),
                Button::LogIn => t("ui.notify.action_log_in"),
                Button::ViewLogs => t("ui.notify.action_view_logs"),
                Button::Open => t("ui.notify.action_open"),
                Button::ShowInFolder => t("ui.notify.action_show_in_folder"),
            },
        })
        .collect();
    cx.show_styled_system_notification(
        SystemNotification {
            tag: post.tag,
            title: post.title,
            body: post.body,
            actions,
        },
        SystemNotificationStyle {
            image,
            category: post.category.map(SharedString::from),
            low_priority: post.low_priority,
            sound: post.sound,
            timeout: look::popup_time(&post.buttons, popup_time(cx)),
        },
    );
}

#[cfg(test)]
mod tests;
